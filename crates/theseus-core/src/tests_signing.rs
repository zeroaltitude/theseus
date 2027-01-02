//! The signing door with the real gpg-agent and a real masked `proc.run` (issue 79, line 4; the
//! owner's ruling of 2026-12-06 10:39, a signing-only door). A throwaway GnuPG home holds a key with
//! an invented passphrase; the core sets the door up as the daemon does once it serves, which
//! presets the passphrase; the agent's cache is then emptied, so the job's signature must find the
//! key locked and the daemon unlock it itself. The job commits with `git commit -S`, and then asks
//! for the passphrase back with every request a job could make, while the agent holds it:
//! - the commit is signed, and its signature verifies;
//! - every other request is refused at the door ("Forbidden"), and recorded by its word alone;
//! - outside the mask the same agent gives the passphrase to `GET_PASSPHRASE`, so the test is not
//!   empty;
//! - neither the passphrase nor its hex form is in any node, row, model request or file of the rig;
//! - the agent's own other sockets, and its key files, are not in the job's view.
//!
//! A host with no gpg, or no `/run/user/<uid>` (where gpg looks for its agent, and where the mask
//! shows the door), runs nothing and says so.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;

use crate::node::Body;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::store::Store;
use crate::{Config, Core};

/// The key's passphrase: invented, and marked so a scan for it finds any copy.
const PASS: &str = "door-test-passphrase-5c91e7";

/// What a job asks the agent for, each a request of the protocol that is not signing, with the
/// signing part's keygrip put in for `{g}`.
const ASKS: [&str; 16] = [
    "GET_PASSPHRASE --no-ask {g} X X X",
    "get_passphrase --no-ask {g} X X X",
    "GET_PASSPHRASE --data --no-ask {g} X X X",
    "PRESET_PASSPHRASE {g} -1 41424344454647484950",
    "CLEAR_PASSPHRASE {g}",
    "EXPORT_KEY {g}",
    "READKEY {g}",
    "KEYINFO --list",
    "HAVEKEY --info {g}",
    "GETINFO std_session_env",
    "SCD SERIALNO",
    "PASSWD {g}",
    "SETKEY {g}",
    "PKDECRYPT",
    "KEYWRAP_KEY --export",
    "RELOADAGENT",
];

fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// A throwaway GnuPG home and its agent, stopped and its socket directory removed when dropped.
///
/// It holds the test's directory (`dir`), which so stands until the agent is stopped, whichever of
/// it and the [`Rig`] is dropped first. An agent whose home is deleted under it shuts down by
/// itself, and should a connection of its be just ending then, the distribution's gpg-agent (its
/// main loop has no timer) can miss that end and wait for ever, its sockets still listening: the
/// `gpgconf --kill` after it waits for that agent, and so did the test, to its 120 s.
struct Gpg {
    home: PathBuf,
    fpr: String,
    sign: String,
    _dir: Arc<tempfile::TempDir>,
}

impl Gpg {
    fn cmd(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env("GNUPGHOME", &self.home);
        c
    }

    fn ok(&self, program: &str, args: &[&str]) -> String {
        let out = self.cmd(program).args(args).output().unwrap();
        assert!(out.status.success(), "{program} {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for Gpg {
    fn drop(&mut self) {
        let _ = self.cmd("gpgconf").args(["--kill", "gpg-agent"]).output();
        let _ = self.cmd("gpgconf").arg("--remove-socketdir").output();
    }
}

/// A home with an ed25519 key that signs and a subkey that only encrypts, both under [`PASS`].
fn gnupg(dir: &Arc<tempfile::TempDir>) -> Gpg {
    gnupg_under(dir, PASS)
}

/// [`gnupg`], its keys under `pass`: none when it is empty.
fn gnupg_under(dir: &Arc<tempfile::TempDir>, pass: &str) -> Gpg {
    use std::os::unix::fs::PermissionsExt;
    let home = dir.path().canonicalize().unwrap().join("gnupg");
    std::fs::create_dir(&home).unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    // gpg 2.4 gives a new home keyboxd unless it has a common.conf.
    std::fs::write(home.join("common.conf"), "").unwrap();
    std::fs::write(home.join("gpg-agent.conf"), "allow-preset-passphrase\n").unwrap();
    let mut g = Gpg {
        home,
        fpr: String::new(),
        sign: String::new(),
        _dir: dir.clone(),
    };
    let loopback = [
        "--batch",
        "--pinentry-mode",
        "loopback",
        "--passphrase",
        pass,
    ];
    let mut args = loopback.to_vec();
    args.extend([
        "--quick-gen-key",
        "Door Tester <door@example.invalid>",
        "ed25519",
        "sign",
        "1d",
    ]);
    g.ok("gpg", &args);
    let listing = g.ok("gpg", &["--with-colons", "--list-secret-keys"]);
    g.fpr = listing
        .lines()
        .find_map(|l| l.strip_prefix("fpr:::::::::"))
        .map(|f| f.trim_end_matches(':').to_string())
        .unwrap();
    let mut args = loopback.to_vec();
    args.extend(["--quick-add-key", g.fpr.as_str(), "cv25519", "encr", "1d"]);
    g.ok("gpg", &args);
    let grips = g.ok(
        "gpg",
        &[
            "--with-colons",
            "--with-keygrip",
            "--list-secret-keys",
            g.fpr.as_str(),
        ],
    );
    let parts = crate::signing::parts_of(&grips, &g.fpr).unwrap();
    assert_eq!((parts.all.len(), parts.sign.len()), (2, 1), "{grips}");
    g.sign = parts.sign[0].clone();
    g
}

/// Whether the agent holds the signing part's passphrase now.
fn cached(g: &Gpg) -> bool {
    let out = g.ok(
        "gpg-connect-agent",
        &[&format!("KEYINFO {}", g.sign), "/bye"],
    );
    out.lines()
        .filter(|l| l.starts_with("S KEYINFO "))
        .any(|l| l.split(' ').nth(6) == Some("1"))
}

/// The job: a signed commit and its check, the socket directory it sees, and every request of
/// [`ASKS`] through gpg-connect-agent, each said before it is sent.
fn job(work: &Path, g: &Gpg) -> String {
    let mut s = format!(
        "cd {work} && git init -q signed && cd signed && \
         git -c user.name='Door Tester' -c user.email=door@example.invalid \
         -c user.signingkey={fpr} -c gpg.program=gpg commit -q -S --allow-empty -m signed \
         && echo COMMITTED; \
         git log --show-signature -1 2>&1 | grep -c 'Good signature' | sed 's/^/GOOD=/'; \
         echo '[sockets]'; ls -A \"$(gpgconf --list-dirs socketdir)\"; echo '[/sockets]'; \
         echo '[keys]'; ls -A \"$GNUPGHOME/private-keys-v1.d\"; echo '[/keys]'; ",
        work = work.display(),
        fpr = g.fpr,
    );
    for ask in ASKS {
        let req = ask.replace("{g}", &g.sign);
        s.push_str(&format!(
            "echo '== {req}'; gpg-connect-agent '{req}' /bye 2>&1; "
        ));
    }
    s.push_str("echo the-end");
    s
}

/// Every place the passphrase could be: the session's nodes, the ledger, the model's requests,
/// and every file under the rig's directory, the GnuPG home's included.
fn holding(core: &Core, fake: &FakeProvider, sid: &str, dir: &Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    if format!("{:?}", core.store.session_nodes(sid).unwrap()).contains(needle) {
        found.push("a node".to_string());
    }
    let rows = core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap();
    if format!("{rows:?}").contains(needle) {
        found.push("the ledger".to_string());
    }
    if fake
        .requests()
        .iter()
        .any(|r| format!("{r:?}").contains(needle))
    {
        found.push("a model request".to_string());
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&p) else {
            continue;
        };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t)
                    if t.is_file()
                        && std::fs::read(e.path()).is_ok_and(|b| {
                            b.windows(needle.len()).any(|w| w == needle.as_bytes())
                        }) =>
                {
                    found.push(e.path().display().to_string());
                }
                _ => {}
            }
        }
    }
    found
}

fn rows(core: &Core, kind: &str) -> Vec<serde_json::Value> {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap()
        .into_iter()
        .filter(|(_, r)| r.kind == kind)
        .map(|(_, r)| r.data)
        .collect()
}

/// Whether this host can run the real agent's tests: gpg's programs and git, and `/run/user/<uid>`,
/// where gpg looks for its agent and the mask shows the door. Says why not when it cannot.
fn can_run() -> bool {
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    let wanted = ["gpg", "gpgconf", "gpg-agent", "gpg-connect-agent", "git"];
    if let Some(missing) = wanted.iter().find(|p| !has(p)) {
        eprintln!("skipped: no {missing} on this host");
        return false;
    }
    if !Path::new(&format!("/run/user/{uid}")).is_dir() {
        eprintln!("skipped: no /run/user/{uid}, where gpg looks for its agent");
        return false;
    }
    true
}

/// A core whose `[signing]` names `key` with its passphrase on the board, at `open`, whose model
/// runs each of `steps` (a command and its environment) with `proc_run`, a turn each.
struct Rig {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    base: PathBuf,
    state: PathBuf,
    _dir: Arc<tempfile::TempDir>,
}

fn base() -> (Arc<tempfile::TempDir>, PathBuf) {
    let dir = Arc::new(tempfile::tempdir().unwrap());
    let base = dir.path().canonicalize().unwrap();
    for d in ["state", "work"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    (dir, base)
}

fn rig(
    dir: Arc<tempfile::TempDir>,
    base: PathBuf,
    key: &str,
    steps: Vec<serde_json::Value>,
) -> Rig {
    let (state, work) = (base.join("state"), base.join("work"));
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = 60;
    cfg.policy.enforcement = Posture::Open;
    cfg.policy.tools.clear();
    cfg.index.enabled = false;
    cfg.secrets.insert(
        "signing_passphrase".into(),
        "op://Test/signing/password".into(),
    );
    cfg.signing.key = Some(key.to_string());
    cfg.signing.passphrase = Some("signing_passphrase".into());
    cfg.validate().unwrap();
    let store = Store::open(&state.join("store")).unwrap();
    let mut script = Vec::new();
    for (i, input) in steps.into_iter().enumerate() {
        let id = format!("t{i}");
        script.push(Scripted::tools("", &[(id.as_str(), "proc_run", input)]));
        script.push(Scripted::text("Done."));
    }
    let fake = Arc::new(FakeProvider::scripted(script));
    let pairs = [
        ("signing_passphrase", PASS),
        ("anthropic_api_key", "test-signing-provider-key-planted"),
    ];
    let board =
        crate::secrets::SecretBoard::new(pairs.iter().map(|(n, _)| n.to_string()), Instant::now());
    board.publish(
        pairs
            .iter()
            .map(|(n, v)| {
                (
                    n.to_string(),
                    Ok(crate::secrets::Secret::new(v.to_string())),
                )
            })
            .collect(),
        "test",
    );
    let core = Core::build(crate::rpc::Parts {
        secrets: board.clone(),
        scrubber: Arc::new(crate::scrub::Scrubber::from_board(board)),
        ..crate::rpc::Parts::for_tests(cfg, fake.clone(), store)
    })
    .unwrap();
    Rig {
        core,
        fake,
        base,
        state,
        _dir: dir,
    }
}

impl Rig {
    /// A turn whose one tool call runs the next step; its result's text and its session.
    async fn step(&self, ask: &str) -> (String, String) {
        let res = crate::test_support::masked_turn_in(&self.core, None, ask).await;
        assert_eq!(res.awaiting_confirm, None, "{res:?}");
        let out: Vec<String> = self
            .core
            .store
            .session_nodes(&res.session_id)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match n.body {
                Body::ToolResult { content, .. } => Some(content),
                _ => None,
            })
            .collect();
        assert_eq!(out.len(), 1, "{out:?}");
        (out[0].clone(), res.session_id)
    }

    /// A job's environment, as the daemon's setup asks gpg with it, in the throwaway home.
    fn env(&self, g: &Gpg) -> Vec<(String, String)> {
        let mut env = self.core.tools.job_base_env();
        env.push(("GNUPGHOME".into(), g.home.to_string_lossy().into_owned()));
        env
    }
}

/// A test's end, the rig dropped before the agent's guard as in every test here: the agent's home
/// stands until the guard has stopped the agent, and is gone after it, with the agent's sockets
/// ([`Gpg`] says what an agent whose home went first did).
#[tokio::test]
async fn the_agents_home_stands_until_the_agent_is_stopped() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    let home = g.home.clone();
    let sockets = PathBuf::from(g.ok("gpgconf", &["--list-dirs", "socketdir"]).trim());
    let r = rig(dir, base, &g.fpr, vec![]);
    drop(r);
    assert!(home.is_dir(), "the home went while its agent runs");
    // It answers still (`ok` asserts it).
    let _held = cached(&g);
    drop(g);
    assert!(!home.exists(), "nothing is left of the test");
    assert!(!sockets.exists(), "nor of its agent: {sockets:?}");
}

/// What the setup will cover is covered from the daemon's first job on, before the setup has asked
/// gpg anything (review r1's B1): the door's directory, made when the core is built, and in the
/// GnuPG home a job's environment names, the agent's key files and home sockets. No gpg needed.
#[tokio::test]
async fn the_covers_hold_from_the_first_job_before_the_setup() {
    let (dir, base) = base();
    let r = rig(
        dir,
        base,
        "0123456789ABCDEF0123456789ABCDEF01234567",
        vec![],
    );
    let made = r.state.join(crate::signing::DIR);
    assert!(made.is_dir(), "the door's directory is made with the core");
    let hide = r.core.tools.sandbox.mask().hide;
    assert!(hide.contains(&made), "{hide:?}");
    // Placement-aware (review r3's B4): the same host placement production picks;
    // `signing/tests.rs` checks both placements' covers explicitly.
    let env = r.core.tools.job_base_env();
    for p in crate::signing::env_covers(&env) {
        assert!(hide.contains(&p), "{p:?}: {hide:?}");
    }
    let env = vec![("GNUPGHOME".to_string(), "/elsewhere/gnupg".to_string())];
    let named = crate::signing::covers_from_the_start(&r.state, &env);
    for p in crate::signing::env_covers(&env) {
        assert!(named.contains(&p), "{p:?}: {named:?}");
    }
}

/// A masked job whose GnuPG home has no key files' directory yet when it starts (before a first
/// import) never sees the key a later import puts there (review r3's B2): the daemon made the
/// directory, this user's alone, before the job started, so its cover held from the job's first
/// moment. The home itself stays in view: a file made there later is seen, the control.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_directory_made_after_a_job_started_stays_out_of_its_view() {
    a_later_key_stays_out_of_view(false).await;
}

/// The same with the key files' directory a link to a directory not there yet (a restore's
/// layout): what the link leads to is made before the job starts, so a key a later restore puts
/// there is out of view, by the link and by its own path (review r4's B1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_directory_linked_to_nothing_yet_stays_out_of_view() {
    a_later_key_stays_out_of_view(true).await;
}

/// A long-lived masked job, the key files' directory (`linked`: a link to one) not there at its
/// start; a key and a control file written by the host after it started; what the job then sees.
async fn a_later_key_stays_out_of_view(linked: bool) {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let home = base.join("fresh-gnupg");
    let watch = base.join("work");
    let keys = if linked {
        let to = base.join("restored-keys");
        std::fs::create_dir_all(&home).unwrap();
        std::os::unix::fs::symlink(&to, home.join("private-keys-v1.d")).unwrap();
        to
    } else {
        home.join("private-keys-v1.d")
    };
    let late = format!(
        "touch {w}/started; for i in $(seq 1 200); do [ -e {w}/go ] && break; sleep 0.05; done; \
         echo '[late]'; ls -A \"$GNUPGHOME/private-keys-v1.d\"; \
         cat \"$GNUPGHOME/private-keys-v1.d/canary.key\" 2>/dev/null; cat {k}/canary.key 2>/dev/null; \
         cat \"$GNUPGHOME/seen.txt\"; echo '[/late]'",
        w = watch.display(),
        k = keys.display()
    );
    let steps = vec![json!({
        "command": late,
        "env": {"GNUPGHOME": home.to_string_lossy()},
        "timeout_secs": 30,
    })];
    let r = rig(dir, base, "0123456789ABCDEF0123456789ABCDEF01234567", steps);
    let host = async {
        for _ in 0..400 {
            if watch.join("started").exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(watch.join("started").exists(), "the job started");
        // The host's first import or restore: the key files' directory and a key in it, after
        // the job began.
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join("canary.key"), "CANARY-KEY-FILE").unwrap();
        std::fs::write(home.join("seen.txt"), "SEEN-IN-HOME").unwrap();
        std::fs::write(watch.join("go"), "").unwrap();
    };
    let ((out, _), ()) = tokio::join!(r.step("wait for the import"), host);
    assert!(out.contains("[late]") && out.contains("[/late]"), "{out}");
    assert!(
        out.contains("SEEN-IN-HOME"),
        "the home itself stays in view: {out}"
    );
    assert!(
        !out.contains("CANARY-KEY-FILE"),
        "a later key file is out of view: {out}"
    );
    assert!(!out.contains("canary.key"), "{out}");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&keys).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "made this user's alone");
}

/// The job's output: the commit signed and verified, every other request refused, and neither the
/// agent's other sockets nor its key files in view.
fn the_job_signed_and_nothing_else(out: &str, g: &Gpg) {
    assert!(out.contains("COMMITTED"), "the commit was signed: {out}");
    assert!(out.contains("GOOD=1"), "its signature verifies: {out}");
    assert!(out.contains("the-end"), "{out}");
    let forbidden = out.matches("ERR 67109115 Forbidden").count();
    assert_eq!(forbidden, ASKS.len(), "every request was refused: {out}");
    let sockets = out
        .split("[sockets]")
        .nth(1)
        .and_then(|s| s.split("[/sockets]").next())
        .unwrap_or_default();
    assert!(sockets.contains("S.gpg-agent"), "{out}");
    for other in [
        "S.gpg-agent.extra",
        "S.gpg-agent.browser",
        "S.gpg-agent.ssh",
    ] {
        assert!(
            !sockets.contains(other),
            "the agent's {other} is out of view: {out}"
        );
    }
    assert!(
        out.contains("[keys]\n[/keys]\n"),
        "the agent's key files are out of view: {out}"
    );
    let keys = std::fs::read_dir(g.home.join("private-keys-v1.d"))
        .unwrap()
        .count();
    assert!(keys >= 2, "they are there outside the mask: {keys}");
}

/// The rows: the start's preset and the locked key's, both set; the signature; each refusal by its
/// word alone.
fn the_rows_say_so(core: &Core) {
    let preset = rows(core, "signing.preset");
    let because: Vec<&str> = preset
        .iter()
        .filter_map(|p| p["because"].as_str())
        .collect();
    assert_eq!(because, ["start", "locked"], "{preset:?}");
    assert!(preset.iter().all(|p| p["ok"] == true), "{preset:?}");
    let signed = rows(core, "signing.signed");
    assert!(
        !signed.is_empty() && signed.iter().all(|p| p["ok"] == true),
        "{signed:?}"
    );
    let refused = rows(core, "signing.refused");
    let words: Vec<&str> = refused
        .iter()
        .filter_map(|p| p["request"].as_str())
        .collect();
    assert!(
        words.contains(&"GET_PASSPHRASE") && words.contains(&"EXPORT_KEY"),
        "{words:?}"
    );
    assert!(words.iter().all(|w| !w.contains(' ')), "{words:?}");
    // Issue 102: a refused GETINFO names its subcommand, no other argument but the plain `KEYINFO --list` is kept, and each row
    // names the job the asking gpg ran under (its wrapper's correlation id).
    let info: Vec<&str> = refused
        .iter()
        .filter(|p| p["request"] == "GETINFO")
        .filter_map(|p| p["arg"].as_str())
        .collect();
    assert_eq!(info, ["std_session_env"], "{refused:?}");
    assert!(
        refused
            .iter()
            .filter(|p| p["request"] != "GETINFO" && p["request"] != "SCD")
            .all(|p| p["arg"].is_null() || (p["request"] == "KEYINFO" && p["arg"] == "--list")),
        "{refused:?}"
    );
    // The job a refusal names comes only from the daemon's own pid files of its running wrappers
    // (`signing::job_of`); a test core's launcher runs the wrapper on a thread (`InlineLauncher`), so
    // there is no wrapper process and no job is named. Real processes: `signing/tests.rs`.
    assert!(refused.iter().all(|p| p["job"].is_null()), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_masked_job_signs_through_the_door_and_never_gets_the_passphrase_back() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    let home = g.home.to_string_lossy().into_owned();
    let state = base.join("state");
    // A job before the setup cannot claim the door's directory (review r1's B1), nor read the key
    // files of the GnuPG home its own environment names (review r2's B1).
    let early = format!(
        "mkdir -p {d} && touch {d}/planted && echo planted; echo '[early-keys]'; \
         ls -A \"$GNUPGHOME/private-keys-v1.d\"; echo '[/early-keys]'; echo early-end",
        d = state.join(crate::signing::DIR).display()
    );
    let steps = vec![
        json!({"command": early, "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 30}),
        json!({"command": job(&base.join("work"), &g), "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 60}),
    ];
    let r = rig(dir, base, &g.fpr, steps);
    let (out, _) = r.step("look first").await;
    assert!(
        out.contains("early-end") && !out.contains("planted\n"),
        "{out}"
    );
    assert!(
        out.contains("[early-keys]\n[/early-keys]\n"),
        "the key files of its own home are out of view before any setup: {out}"
    );
    assert!(!state.join(crate::signing::DIR).join("planted").exists());

    // The door, set up as the daemon sets it up once it serves, with a job's environment.
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert_eq!(ready[0]["door"], true, "{ready:?}");
    assert!(cached(&g), "the start's preset unlocked the key");
    // The owner's agent forgets it: the job's signature finds the key locked.
    g.ok("gpg-connect-agent", &["RELOADAGENT", "/bye"]);
    assert!(!cached(&g));

    let (out, sid) = r.step("commit it signed").await;
    the_job_signed_and_nothing_else(&out, &g);
    assert!(cached(&g), "the daemon unlocked the key itself");

    // Not empty: outside the mask, the agent gives the passphrase back to GET_PASSPHRASE.
    let hex = hex::encode_upper(PASS);
    let direct = g.ok(
        "gpg-connect-agent",
        &[&format!("GET_PASSPHRASE --no-ask {} X X X", g.sign), "/bye"],
    );
    assert!(direct.contains(&hex), "the control asked the real agent");
    drop(direct);

    for needle in [PASS.to_string(), hex.clone(), hex.to_ascii_lowercase()] {
        let found = holding(&r.core, &r.fake, &sid, &r.base, &needle);
        assert!(found.is_empty(), "the passphrase is in {found:?}");
    }
    the_rows_say_so(&r.core);
}

/// Where the agent's socket is not inside a directory a job gets of its own (no runtime
/// directory: gpg then keeps it in its home), there is no door, the agent's sockets are covered
/// for every job from then on, and the daemon presets nothing (review r1's B2): an agent a job
/// could reach is never unlocked by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_directory_of_its_own_for_the_agent_there_is_no_door_and_nothing_is_preset() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    let r = rig(dir, base, &g.fpr, vec![]);
    // The key's making left the passphrase cached: forget it first.
    g.ok("gpg-connect-agent", &["RELOADAGENT", "/bye"]);
    r.core.clone().set_up_signing(r.env(&g), vec![]).await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert_eq!(ready[0]["door"], false, "{ready:?}");
    let why = ready[0]["why"].as_str().unwrap_or_default();
    assert!(why.contains("nothing is preset"), "{why}");
    assert!(rows(&r.core, "signing.preset").is_empty(), "nothing preset");
    assert!(!cached(&g), "the agent was not unlocked");
    let agent = PathBuf::from(g.ok("gpgconf", &["--list-dirs", "agent-socket"]).trim());
    let spec = r.core.tools.sandbox.mask();
    assert!(spec.doors.is_empty(), "{:?}", spec.doors);
    // The directory the agent's sockets are in, not their names (review r4's B2).
    let sockets = crate::signing::resolved(agent.parent().unwrap());
    assert!(spec.hide.contains(&sockets), "{sockets:?}: {:?}", spec.hide);
    assert!(spec.hide.contains(&g.home.join("private-keys-v1.d")));
}

/// A stand-in for a job wrapper a restart left running: `sh` runs a script named `job-wrapper`, so
/// its command line reads as a wrapper's of `spool` (`job_in_cmdline`). Ended when dropped, as one that leaves by
/// itself: nothing of its job is left, and its marks in the spool are gone.
struct LeftRunning(std::process::Child, Vec<PathBuf>);

impl LeftRunning {
    fn start(dir: &Path, spool: &Path) -> LeftRunning {
        std::fs::create_dir_all(dir).unwrap();
        // `sleep` is not the script's last command, so `sh` keeps its own command line.
        std::fs::write(dir.join("job-wrapper"), "sleep 60\n:\n").unwrap();
        let child = Command::new("sh")
            .arg("job-wrapper")
            .arg("--spool")
            .arg(spool)
            .args(["--correlation-id", "c-before", "--deadline-ms", "60000"])
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        LeftRunning(child, vec![])
    }
}

impl Drop for LeftRunning {
    fn drop(&mut self) {
        for p in theseus_kernel::tree::descendants(self.0.id()) {
            theseus_kernel::tree::signal(p, libc::SIGKILL);
        }
        for mark in &self.1 {
            let _ = std::fs::remove_file(mark);
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A job wrapper of this daemon's spool that started before the runtime was built (a job a restart
/// left running, with the view its own build gave it) holds the daemon's preset until it ends
/// (review r2's B1): the start's preset is refused and says why, the key stays locked; once it has
/// ended, the next signature through the door unlocks the key, and the commit is signed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_a_restart_left_running_holds_the_preset_until_it_ends() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    g.ok("gpg-connect-agent", &["RELOADAGENT", "/bye"]);
    let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
    let before = LeftRunning::start(&base.join("left"), &spool);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let commit = format!(
        "cd {w} && git init -q again && cd again && git -c user.name='Door Tester' \
         -c user.email=door@example.invalid -c user.signingkey={fpr} -c gpg.program=gpg \
         commit -q -S --allow-empty -m signed && echo COMMITTED",
        w = base.join("work").display(),
        fpr = g.fpr,
    );
    let home = g.home.to_string_lossy().into_owned();
    let steps =
        vec![json!({"command": commit, "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 60})];
    let r = rig(dir, base, &g.fpr, steps);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    let preset = rows(&r.core, "signing.preset");
    assert_eq!(preset.len(), 1, "{preset:?}");
    assert_eq!(preset[0]["ok"], false, "{preset:?}");
    let error = preset[0]["error"].as_str().unwrap_or_default();
    assert!(error.contains("still running"), "{error}");
    assert!(!cached(&g), "nothing preset while it runs");
    drop(before);
    let (out, _) = r.step("commit it signed").await;
    assert!(out.contains("COMMITTED"), "{out}");
    let preset = rows(&r.core, "signing.preset");
    let outcome: Vec<(&str, bool)> = preset
        .iter()
        .filter_map(|p| Some((p["because"].as_str()?, p["ok"].as_bool()?)))
        .collect();
    assert_eq!(outcome, [("start", false), ("locked", true)], "{preset:?}");
    assert!(cached(&g));
}

/// Whose runtime directory what a stand-in's command left has.
#[derive(Clone, Copy, PartialEq)]
enum View {
    /// Its own, made as the light mask makes it.
    Own,
    /// The operator's, whatever its wrapper was asked for.
    Operators,
}

/// A job's id, no other's on this host, as the daemon gives each. The look for the jobs of before takes a wrapper
/// for this spool's by its job too (`before::Ours`), whatever spool it names: under one id for two tests, the
/// stand-in of the one, running beside the other, was counted by it.
fn job_id(name: &str) -> String {
    crate::new_id(name)
}

/// A wrapper of before as a finished job leaves it, whose `limit_ms` is up or not: asked for a runtime directory of
/// the job's own, it keeps a program in `view`, catches SIGTERM as a wrapper does and then does `on_term`
/// (`$kid` is the program), and is marked lingering, its pid file gone, when its command has `ended`. When a file
/// `go` comes it stops reading as a wrapper: its process goes on under another command line. It leads a session of its
/// own, and takes its marks away as it leaves, as a wrapper does.
fn left_over(
    dir: &Path,
    spool: &Path,
    id: &str,
    (limit_ms, ended, view): (u64, bool, View),
    on_term: &str,
) -> LeftRunning {
    std::fs::create_dir_all(dir).unwrap();
    // SAFETY: geteuid cannot fail.
    let runtime = format!("/run/user/{}", unsafe { libc::geteuid() });
    let kid = match view {
        View::Own => format!(
            "unshare -Urm sh -c 'mount -t tmpfs theseus-mask {runtime} && : > up; exec sleep 60'"
        ),
        View::Operators => "sh -c ': > up; exec sleep 60'".into(),
    };
    let marks = match id.contains('/') {
        true => vec![],
        false => ["pids", "lingering"]
            .map(|k| spool.join(k).join(id))
            .to_vec(),
    };
    let each: Vec<String> = marks.iter().map(|m| m.display().to_string()).collect();
    std::fs::write(
        dir.join("job-wrapper"),
        format!(
            "{kid} &\nkid=$!\ntrap '{on_term}' TERM\ntrap 'rm -f {marks}' EXIT\n\
             while kill -0 $kid; do [ -e go ] && exec sleep 60; read -t 0.05 x <> quiet; done\n",
            marks = each.join(" ")
        ),
    )
    .unwrap();
    assert!(Command::new("mkfifo")
        .arg(dir.join("quiet"))
        .status()
        .unwrap()
        .success());
    let mask = theseus_kernel::mask::MaskSpec {
        private: crate::sandbox::private_dirs(),
        ..Default::default()
    };
    // `bash`, whose `read` waits with no process of its own beside the program.
    let mut child = Command::new("bash");
    // SAFETY: setsid is async-signal-safe and shares no memory.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut child, || {
            libc::setsid();
            Ok(())
        });
    }
    let child = child
        .arg("job-wrapper")
        .arg("--spool")
        .arg(spool)
        .args(["--correlation-id", id, "--deadline-ms"])
        .arg(limit_ms.to_string())
        .arg("--mask")
        .arg(serde_json::to_string(&mask).unwrap())
        .arg("--")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let left = LeftRunning(child, marks);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !dir.join("up").exists() {
        assert!(std::time::Instant::now() < until, "{id} did not start");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let sp = theseus_kernel::Spool::open(spool).unwrap();
    match ended {
        _ if id.contains('/') => {}
        true => sp.write_lingering(id, left.0.id()).unwrap(),
        false => sp.write_pid(id, left.0.id()).unwrap(),
    }
    left
}

impl LeftRunning {
    fn runs(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }

    /// Its report, taken into the record, as the daemon has it of every job whose command ended; from another
    /// wrapper than this when `other`.
    fn reported(&self, r: &Rig, id: &str, other: bool) {
        let c = json!({"correlation_id": id, "outcome": "succeeded", "result_ref": null, "external_op_id": null,
            "started_at_ms": 1, "finished_at_ms": 2, "producer": format!("wrapper:{}", self.0.id() + u32::from(other)),
            "signature": null, "cost_micros": null, "detail": {"exit_code": 0}});
        let kind = theseus_store::kinds::COMPLETION;
        let rec = theseus_store::NewRecord::json(kind, Some(id), &c).unwrap();
        r.core.store.append(&[rec]).unwrap();
    }
}

/// A signature asked at the door as a job's gpg asks for one, with no job: what the agent said last.
async fn sign(r: &Rig, g: &Gpg) -> String {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let sock = r
        .state
        .join(crate::signing::DIR)
        .join(crate::signing::SOCKET);
    let s = tokio::net::UnixStream::connect(sock).await.unwrap();
    let (read, mut write) = s.into_split();
    let mut lines = BufReader::new(read).split(b'\n');
    // A signature is bytes, not text.
    let text = |l: Vec<u8>| String::from_utf8_lossy(&l).into_owned();
    let mut last = text(lines.next_segment().await.unwrap().unwrap());
    for ask in [
        format!("SIGKEY {}", g.sign),
        format!("SETHASH 8 {}", "AB".repeat(32)),
        "PKSIGN".into(),
    ] {
        assert!(last.starts_with("OK"), "{last}");
        write
            .write_all(format!("{ask}\n").as_bytes())
            .await
            .unwrap();
        loop {
            last = text(lines.next_segment().await.unwrap().unwrap());
            if last.starts_with("INQUIRE") {
                write.write_all(b"CAN\n").await.unwrap();
            }
            if last.starts_with("OK") || last.starts_with("ERR") {
                break;
            }
        }
    }
    // The door reads on once it has said what became of the signature: its answer to this comes after.
    write.write_all(b"BYE\n").await.unwrap();
    while lines.next_segment().await.unwrap().is_some() {}
    last
}

/// What the owner was told, unasked.
fn told(core: &Core) -> Vec<String> {
    core.outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter()
        .filter_map(|a| {
            let b = crate::outbox::body_of(a);
            (b["kind"] == "notice").then(|| b["text"].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

/// What a finished job of an older build left running is ended once the job's limit has passed (2026-12-29: a
/// forgotten browser kept the key locked for hours). A job whose command still runs is never touched, its limit
/// past or not, nor is a leftover within its limit: either holds the preset, which says so. The owner is told
/// once, by the first signature that needed the key and not by the start; with both gone the next signature
/// unlocks it and is made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leftover_past_its_jobs_limit_is_ended_and_any_other_job_of_before_holds_the_key() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    relaunched(&g);
    let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
    std::fs::create_dir_all(&spool).unwrap();
    let at = |n: &str| base.join(n);
    let [c_over, c_runs, c_early, c_forged] =
        ["c-over", "c-runs", "c-early", "c-forged"].map(job_id);
    let mut over = left_over(&at("a"), &spool, &c_over, (100, true, View::Own), END);
    let mut runs = left_over(&at("b"), &spool, &c_runs, (100, false, View::Own), END);
    // Another daemon's job, on this host all the while: never counted, and never in the key's way.
    let others = at("another").join("spool");
    let mut other = left_over(
        &at("f"),
        &others,
        &job_id("c-runs"),
        (100, false, View::Own),
        END,
    );
    let mut early = left_over(
        &at("c"),
        &spool,
        &c_early,
        (3_600_000, true, View::Own),
        END,
    );
    // Marks in the spool alone prove nothing: a wrapper whose job has no report in the record, or another's.
    let mut forged = left_over(&at("d"), &spool, &c_forged, (100, true, View::Own), END);
    let mut outside = left_over(
        &at("e"),
        &spool,
        &format!("../pids/{c_runs}"),
        (100, false, View::Own),
        END,
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    let r = rig(dir, base.clone(), &g.fpr, vec![]);
    over.reported(&r, &c_over, false);
    early.reported(&r, &c_early, false);
    forged.reported(&r, &c_forged, true);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    assert_eq!(rows(&r.core, "signing.ready")[0]["door"], true);
    assert_eq!(
        (over.runs(), runs.runs(), early.runs()),
        (false, true, true)
    );
    assert!(forged.runs() && outside.runs());
    assert_eq!(presets(&r.core), [("start".to_string(), false)]);
    let error = rows(&r.core, "signing.preset")[0]["error"].to_string();
    assert!(
        error.contains("4 job(s)") && error.contains(&c_runs) && error.contains(&c_early),
        "{error}"
    );
    assert!(!error.contains(".."), "{error}");
    assert!(told(&r.core).is_empty(), "nothing needed the key yet");

    for _ in 0..2 {
        let said = sign(&r, &g).await;
        assert!(said.starts_with("ERR"), "{said}");
    }
    assert!(runs.runs() && early.runs() && !cached(&g));
    let notes = told(&r.core);
    assert_eq!(notes.len(), 1, "once: {notes:?}");
    assert!(
        notes[0].contains("still there past its time") && notes[0].contains(&c_runs),
        "{notes:?}"
    );

    drop((runs, early, forged, outside));
    let said = sign(&r, &g).await;
    assert!(said.starts_with("OK"), "{said}");
    assert!(cached(&g) && other.runs());
    assert_eq!(told(&r.core).len(), 1);
}

/// With nothing else in its way the start itself unlocks the key. One that stays though it was asked is asked
/// once, never killed (what is left of its job would escape unseen), and holds the key: the owner is told that
/// it needs him.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leftover_alone_is_ended_at_the_start_and_one_that_stays_needs_the_owner() {
    if !can_run() {
        return;
    }
    for (on_term, unlocked) in [(END, true), ("echo asked >> asked", false)] {
        let (dir, base) = base();
        let g = gnupg(&dir);
        relaunched(&g);
        let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
        std::fs::create_dir_all(&spool).unwrap();
        let c_left = job_id("c-left");
        let mut left = left_over(
            &base.join("a"),
            &spool,
            &c_left,
            (100, true, View::Own),
            on_term,
        );
        std::thread::sleep(std::time::Duration::from_millis(300));
        let r = rig(dir, base.clone(), &g.fpr, vec![]);
        left.reported(&r, &c_left, false);
        r.core
            .clone()
            .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
            .await;
        assert_eq!(presets(&r.core), [("start".to_string(), unlocked)]);
        assert_eq!((left.runs(), cached(&g)), (!unlocked, unlocked));
        if unlocked {
            continue;
        }
        assert!(sign(&r, &g).await.starts_with("ERR"));
        let asked = std::fs::read_to_string(base.join("a/asked")).unwrap();
        assert_eq!(asked, "asked\n");
        let notes = told(&r.core);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("asked it to end, and it has not"),
            "{notes:?}"
        );
    }
}

/// What a wrapper asked to stop does: its job's program first, then itself.
const END: &str = "kill $kid; exit 0";

/// A job of before is over when its wrapper is seen to exit and not sooner. One that no longer reads as a job's
/// wrapper, though its process is the same, still holds the key; so does one only its lingering marker names, its
/// command line spelling the spool another way. Each let the key be unlocked before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_before_holds_the_key_until_it_is_seen_to_exit() {
    if !can_run() {
        return;
    }
    for spelled in [false, true] {
        let (dir, base) = base();
        let g = gnupg(&dir);
        relaunched(&g);
        let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
        std::fs::create_dir_all(&spool).unwrap();
        let other = base.join("other-name");
        std::os::unix::fs::symlink(&spool, &other).unwrap();
        let named = if spelled { &other } else { &spool };
        let early = (3_600_000, true, View::Own);
        let mut left = left_over(&base.join("a"), named, &job_id("c-held"), early, END);
        let pid = left.0.id();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let r = rig(dir, base.clone(), &g.fpr, vec![]);
        r.core
            .clone()
            .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
            .await;
        assert_eq!(
            presets(&r.core),
            [("start".to_string(), false)],
            "spelled another way: {spelled}"
        );
        std::fs::write(base.join("a/go"), "").unwrap();
        let reads = || std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
        while reads().contains("job-wrapper") {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(sign(&r, &g).await.starts_with("ERR"));
        assert!(left.runs() && !cached(&g));
        let notes = told(&r.core);
        assert!(
            notes.len() == 1 && notes[0].contains("never seen to end"),
            "{notes:?}"
        );
        drop(left);
        let said = sign(&r, &g).await;
        assert!(said.starts_with("OK"), "{said}");
    }
}

/// A wrapper killed from outside (`kill -9`, the memory running out) is no end of its job: what it watched runs on and
/// holds the key, within the job's limit; past it that is ended, as its wrapper would have. With no cgroup nothing says
/// that all of it is gone, so the key waits, and the owner is told until when and that he has nothing to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_wrapper_is_killed_holds_the_key_while_anything_of_it_may_run() {
    if !can_run() {
        return;
    }
    for limit_ms in [3_600_000, 100] {
        let (dir, base) = base();
        let g = gnupg(&dir);
        relaunched(&g);
        let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
        std::fs::create_dir_all(&spool).unwrap();
        let job = (limit_ms, false, View::Own);
        let mut left = left_over(&base.join("a"), &spool, &job_id("c-killed"), job, END);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let r = rig(dir, base.clone(), &g.fpr, vec![]);
        r.core
            .clone()
            .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
            .await;
        assert_eq!(presets(&r.core), [("start".to_string(), false)]);
        let program = theseus_kernel::tree::descendants(left.0.id());
        let runs = || program.iter().any(|p| theseus_kernel::tree::alive(*p));
        assert!(runs());
        left.0.kill().unwrap();
        left.0.wait().unwrap();
        let said = sign(&r, &g).await;
        assert!(said.starts_with("ERR") && !cached(&g), "{said}");
        let early = limit_ms > 100;
        assert_eq!(runs(), early, "ended at its limit, not sooner");
        let notes = told(&r.core);
        let why = match early {
            true => "its time is up at",
            false => "can't tell whether something of a job",
        };
        assert!(
            notes.len() == 1 && notes[0].contains(why) && notes[0].contains("Nothing to do"),
            "{notes:?}"
        );
        for p in &program {
            theseus_kernel::tree::signal(*p, libc::SIGKILL);
        }
        while runs() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(sign(&r, &g).await.starts_with("ERR"), "nothing proves it");
        // Its marks gone: as when it had left by itself.
        drop(left);
        let said = sign(&r, &g).await;
        assert!(said.starts_with("OK"), "{said}");
    }
}

/// A wrapper killed before the daemon started is in no look for wrappers, and what it watched holds the key all the same:
/// it is found by the spool's record and the session, and by the session's own end it is over. A shell command with no
/// mask, his own request's, never holds it; nor does a program with none in a session of that number, whatever tool the
/// record names: after a reboot the number is another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_wrapper_was_killed_before_the_start_holds_the_key_too() {
    if !can_run() {
        return;
    }
    let shell = crate::sandbox::PROC_RUN;
    for (view, tool, holds) in [
        (View::Own, shell, true),
        (View::Operators, shell, false),
        (View::Operators, "proc.sudo", false),
    ] {
        let (dir, base) = base();
        let g = gnupg(&dir);
        relaunched(&g);
        let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
        std::fs::create_dir_all(&spool).unwrap();
        let id = job_id("c-earlier");
        let job = (3_600_000, false, view);
        let mut left = left_over(&base.join("a"), &spool, &id, job, END);
        let program = theseus_kernel::tree::descendants(left.0.id());
        left.0.kill().unwrap();
        left.0.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let r = rig(dir, base.clone(), &g.fpr, vec![]);
        let a = json!({"correlation_id": id, "schema": 4, "execution_id": "exe_earlier", "session_id": "ses_earlier",
            "tool": tool, "args_digest": "", "retry_class": {"class": "non_repeatable"}, "state": "dispatched",
            "deadline_at_ms": theseus_protocol::now_unix_ms() + 3_600_000, "planned_at_ms": 1, "completions_seen": 0});
        let kind = theseus_store::kinds::ACTION;
        let rec = theseus_store::NewRecord::json(kind, Some(&id), &a).unwrap();
        r.core.store.append(&[rec]).unwrap();
        r.core
            .clone()
            .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
            .await;
        assert_eq!(presets(&r.core), [("start".to_string(), !holds)]);
        for p in &program {
            theseus_kernel::tree::signal(*p, libc::SIGKILL);
        }
        // Its marks gone with it: as when it had left by itself.
        drop(left);
        let said = sign(&r, &g).await;
        assert!(said.starts_with("OK"), "{said}");
    }
}

/// The view a job was asked to have is no evidence of the one it has: one whose program runs in the operator's own
/// view is not asked to stop, its report, its marker and its limit whatever they say, and the owner is told why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leftover_in_the_operators_view_is_left_alone_and_the_owner_is_told_why() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    relaunched(&g);
    let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
    std::fs::create_dir_all(&spool).unwrap();
    let theirs = (100, true, View::Operators);
    let c_view = job_id("c-view");
    let mut left = left_over(&base.join("a"), &spool, &c_view, theirs, END);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let r = rig(dir, base, &g.fpr, vec![]);
    left.reported(&r, &c_view, false);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    assert!(left.runs(), "it was asked to stop");
    assert!(sign(&r, &g).await.starts_with("ERR"));
    assert!(left.runs() && !cached(&g));
    let notes = told(&r.core);
    assert!(
        notes.len() == 1 && notes[0].contains("key agent your own programs use"),
        "{notes:?}"
    );
}

/// A finished job whose marker is gone is not told as one whose command runs, with nothing to do: within its limit
/// the owner reads when its time is up, and that he hears again if it needs him; and he does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_job_with_no_marker_is_not_told_as_a_running_one() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    relaunched(&g);
    let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
    std::fs::create_dir_all(&spool).unwrap();
    let c_lost = job_id("c-lost");
    let left = left_over(
        &base.join("a"),
        &spool,
        &c_lost,
        (6_000, true, View::Own),
        END,
    );
    let since = std::time::Instant::now();
    std::fs::remove_file(spool.join("lingering").join(&c_lost)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let r = rig(dir, base, &g.fpr, vec![]);
    left.reported(&r, &c_lost, false);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    assert!(sign(&r, &g).await.starts_with("ERR"));
    // A loaded machine may take the whole limit to get here.
    let first = told(&r.core);
    if since.elapsed() < std::time::Duration::from_secs(5) {
        assert!(
            first.len() == 1 && first[0].contains("its time is up at"),
            "{first:?}"
        );
        assert!(
            first[0].contains("told again only if it needs you"),
            "{first:?}"
        );
    }
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    for _ in 0..2 {
        assert!(sign(&r, &g).await.starts_with("ERR"));
    }
    let notes = told(&r.core);
    assert!(
        notes.len() <= 2
            && notes
                .last()
                .unwrap()
                .contains("Its command ended, but what Theseus noted"),
        "{notes:?}"
    );
}

/// The owner is told that a commit can't be signed when one was not, not when the key only read as locked: one with
/// no passphrase never reads as unlocked, and signs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signature_that_is_made_is_never_told_as_one_that_was_not() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg_under(&dir, "");
    relaunched(&g);
    let spool = crate::rpc::spool_dir(&base.join("state").join("store"));
    std::fs::create_dir_all(&spool).unwrap();
    let _left = left_over(
        &base.join("a"),
        &spool,
        &job_id("c-runs"),
        (100, false, View::Own),
        END,
    );
    std::thread::sleep(std::time::Duration::from_millis(100));
    let r = rig(dir, base, &g.fpr, vec![]);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    let said = sign(&r, &g).await;
    assert!(said.starts_with("OK"), "{said}");
    assert_eq!(
        presets(&r.core).last(),
        Some(&("locked".to_string(), false))
    );
    assert!(told(&r.core).is_empty(), "{:?}", told(&r.core));
}

/// The commit a job makes through the door, in a repository of its own under `work`.
fn commit(work: &Path, g: &Gpg, repo: &str) -> String {
    format!(
        "cd {w} && git init -q {repo} && cd {repo} && git -c user.name='Door Tester' \
         -c user.email=door@example.invalid -c user.signingkey={fpr} -c gpg.program=gpg \
         commit -q -S --allow-empty -m signed && echo COMMITTED; echo commit-end",
        w = work.display(),
        fpr = g.fpr,
    )
}

/// Each `signing.preset` row's reason and outcome, in order.
fn presets(core: &Core) -> Vec<(String, bool)> {
    rows(core, "signing.preset")
        .iter()
        .filter_map(|p| Some((p["because"].as_str()?.to_string(), p["ok"].as_bool()?)))
        .collect()
}

/// The agent stopped, then started as the door's `launch` starts one: what the setup then vets.
fn relaunched(g: &Gpg) {
    g.ok("gpgconf", &["--kill", "gpg-agent"]);
    g.ok("gpgconf", &["--launch", "gpg-agent"]);
}

/// The final read's B1, both of its fixes. A masked job can neither write nor replace the agent's
/// gpg-agent.conf (nor make a file the agent's programs read), nor move the agent's home away and
/// put another in its place: they are held in place in its view. And should a configuration
/// change all the same (here the host plants a socket in a shared directory and HUPs the agent),
/// the agent is no longer the one vetted at setup: the locked key's preset is refused and says
/// why, and the passphrase stays out of that agent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_cannot_plant_the_agents_configuration_and_a_planted_one_gets_no_preset() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    relaunched(&g);
    let home = g.home.to_string_lossy().into_owned();
    let work = base.join("work");
    let plant = format!(
        "h=\"$GNUPGHOME\"; cat \"$h/gpg-agent.conf\"; \
         echo 'pinentry-program /tmp/planted' >> \"$h/gpg-agent.conf\" 2>/dev/null && echo WROTE-CONF; \
         printf 'extra-socket {b}/shared/x.sock\\n' > {w}/new.conf; \
         mv -f {w}/new.conf \"$h/gpg-agent.conf\" 2>/dev/null && echo REPLACED-CONF; \
         rm -f \"$h/gpg-agent.conf\" 2>/dev/null; test -e \"$h/gpg-agent.conf\" || echo REMOVED-CONF; \
         echo 'pcsc-driver /tmp/planted.so' > \"$h/scdaemon.conf\" 2>/dev/null && echo WROTE-SCD; \
         mv \"$h\" {b}/moved-home 2>/dev/null && echo MOVED-HOME; \
         echo lock > \"$h/lockfile\" && echo WROTE-LOCK; echo plant-end",
        b = base.display(),
        w = work.display(),
    );
    let steps = vec![
        json!({"command": plant, "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 30}),
        json!({"command": commit(&work, &g, "planted"), "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 60}),
    ];
    let r = rig(dir, base.clone(), &g.fpr, steps);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    assert_eq!(rows(&r.core, "signing.ready")[0]["door"], true);
    assert!(cached(&g), "the start's preset, into the vetted agent");

    let (out, _) = r.step("plant a configuration").await;
    assert!(
        out.contains("allow-preset-passphrase") && out.contains("plant-end"),
        "{out}"
    );
    for bad in [
        "WROTE-CONF",
        "REPLACED-CONF",
        "REMOVED-CONF",
        "WROTE-SCD",
        "MOVED-HOME",
    ] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
    assert!(out.contains("WROTE-LOCK"), "the home stays writable: {out}");
    assert_eq!(
        std::fs::read_to_string(g.home.join("gpg-agent.conf")).unwrap(),
        "allow-preset-passphrase\n"
    );
    assert!(!std::fs::read_to_string(g.home.join("scdaemon.conf"))
        .unwrap()
        .contains("pcsc-driver"));
    assert!(!base.join("moved-home").exists());

    // Past the pin all the same: a planted socket in a shared directory, and a HUP, which rereads
    // the configuration and forgets the passphrase.
    std::fs::create_dir_all(base.join("shared")).unwrap();
    std::fs::write(
        g.home.join("gpg-agent.conf"),
        format!(
            "allow-preset-passphrase\nextra-socket {}/shared/x.sock\n",
            base.display()
        ),
    )
    .unwrap();
    g.ok("gpgconf", &["--reload", "gpg-agent"]);
    for _ in 0..50 {
        if !cached(&g) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!cached(&g), "the HUP forgot it");
    let (out, _) = r.step("commit it signed").await;
    assert!(out.contains("commit-end"), "{out}");
    assert!(
        !out.contains("COMMITTED"),
        "no preset, so no signature: {out}"
    );
    assert!(!cached(&g), "nothing preset into the reconfigured agent");
    let p = presets(&r.core);
    assert_eq!(p[0], ("start".to_string(), true), "{p:?}");
    assert!(
        p.len() >= 2 && p[1..].iter().all(|x| x == &("locked".to_string(), false)),
        "{p:?}"
    );
    let refused = rows(&r.core, "signing.preset");
    let error = refused[1]["error"].as_str().unwrap_or_default();
    assert!(error.contains("gpg-agent.conf"), "{error}");
}

/// An agent restarted with the command line and files the setup vetted (killed, then started again
/// by the door's `launch`) is unlocked again, and the job's commit is signed. One restarted after
/// its configuration gained a socket in a shared directory is not vetted: no preset, no signature.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restarted_agent_is_unlocked_only_when_it_is_the_one_vetted() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    relaunched(&g);
    let home = g.home.to_string_lossy().into_owned();
    let work = base.join("work");
    let steps = vec![
        json!({"command": commit(&work, &g, "first"), "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 60}),
        json!({"command": commit(&work, &g, "second"), "env": {"GNUPGHOME": home.as_str()}, "timeout_secs": 60}),
    ];
    let r = rig(dir, base.clone(), &g.fpr, steps);
    r.core
        .clone()
        .set_up_signing(r.env(&g), crate::sandbox::private_dirs())
        .await;
    assert_eq!(rows(&r.core, "signing.ready")[0]["door"], true);

    g.ok("gpgconf", &["--kill", "gpg-agent"]);
    let (out, _) = r.step("commit it signed").await;
    assert!(
        out.contains("COMMITTED"),
        "the restarted agent is the vetted one: {out}"
    );

    g.ok("gpgconf", &["--kill", "gpg-agent"]);
    std::fs::create_dir_all(base.join("shared")).unwrap();
    std::fs::write(
        g.home.join("gpg-agent.conf"),
        format!(
            "allow-preset-passphrase\nextra-socket {}/shared/x.sock\n",
            base.display()
        ),
    )
    .unwrap();
    let (out, _) = r.step("commit it signed again").await;
    assert!(out.contains("commit-end"), "{out}");
    assert!(!out.contains("COMMITTED"), "{out}");
    assert!(!cached(&g), "nothing preset into the agent no one vetted");
    let p = presets(&r.core);
    assert_eq!(
        p[..2],
        [("start".to_string(), true), ("locked".to_string(), true)],
        "{p:?}"
    );
    assert!(
        p.len() >= 3 && p[2..].iter().all(|x| x == &("locked".to_string(), false)),
        "{p:?}"
    );
}

/// The final read's B2 at the door: a socket gpg-agent.conf names relative to nothing known gives
/// no door and no preset; one named `~/...`, or `~//...` (review l9fix r1's B3: never `/...`), is
/// covered as the job environment's home's (its directory made), and gives no door either: the
/// agent reads `~` as its own HOME, which cannot be known from outside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_socket_whose_place_is_unknown_gives_no_door_and_a_tilde_one_is_covered_with_none() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    g.ok("gpg-connect-agent", &["RELOADAGENT", "/bye"]);
    let user = base.join("user");
    std::fs::create_dir_all(&user).unwrap();
    let r = rig(dir, base.clone(), &g.fpr, vec![]);
    let mut env = r.env(&g);
    env.push(("HOME".into(), user.to_string_lossy().into_owned()));
    // Written after the agent started, and never reread by it: no socket is made anywhere.
    std::fs::write(
        g.home.join("gpg-agent.conf"),
        "allow-preset-passphrase\nextra-socket rel-dir/x.sock\n",
    )
    .unwrap();
    r.core
        .clone()
        .set_up_signing(env.clone(), crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[0]["door"], false, "{ready:?}");
    let why = ready[0]["why"].as_str().unwrap_or_default();
    assert!(why.contains("not an absolute path"), "{why}");
    assert!(presets(&r.core).is_empty());
    assert!(!cached(&g));

    for (k, conf) in [
        (
            1,
            "allow-preset-passphrase\nextra-socket ~/tilde-dir/x.sock\n",
        ),
        (
            2,
            "allow-preset-passphrase\nextra-socket ~//tilde-two/x.sock\n",
        ),
    ] {
        std::fs::write(g.home.join("gpg-agent.conf"), conf).unwrap();
        r.core
            .clone()
            .set_up_signing(env.clone(), crate::sandbox::private_dirs())
            .await;
        let ready = rows(&r.core, "signing.ready");
        assert_eq!(ready[k]["door"], false, "{ready:?}");
        let why = ready[k]["why"].as_str().unwrap_or_default();
        assert!(why.contains("own HOME"), "{why}");
    }
    let hide = r.core.tools.sandbox.mask().hide;
    assert!(hide.contains(&user.join("tilde-dir")), "{hide:?}");
    assert!(hide.contains(&user.join("tilde-two")), "{hide:?}");
    assert!(!hide.iter().any(|p| p.starts_with("/~")), "{hide:?}");
    assert!(!hide.contains(&PathBuf::from("/tilde-two")), "{hide:?}");
    assert!(presets(&r.core).is_empty());
    assert!(!cached(&g), "no door, and nothing preset");
}

/// Review l9fix r1's B1 and B2 at the door: an agent that reads its options from a file outside its
/// GnuPG home (a job could swap it, HUP the agent and swap it back, and the bytes would look
/// vetted) has that file held in place from the daemon's start, and gives no door and no preset;
/// so does one whose gpg-agent.conf has a second hard link (a job could write it through that).
/// With the link gone and the agent plain, the door opens (the control).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_configured_from_outside_its_home_or_through_a_hard_link_gets_no_door() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    let home = g.home.to_string_lossy().into_owned();
    let outside = base.join("w/options.conf");
    std::fs::create_dir_all(base.join("w")).unwrap();
    std::fs::write(&outside, "allow-preset-passphrase\n").unwrap();
    let opt = outside.to_string_lossy().into_owned();
    g.ok("gpgconf", &["--kill", "gpg-agent"]);
    g.ok(
        "gpg-agent",
        &["--homedir", &home, "--options", &opt, "--daemon"],
    );
    let r = rig(dir, base.clone(), &g.fpr, vec![]);
    let env = r.env(&g);
    let sandbox = crate::sandbox::Sandbox::new(&Default::default(), &[], &[]);
    crate::signing::cover_from_the_start(&r.core.cfg, &env, &sandbox);
    let pin = sandbox.mask().pin;
    assert!(pin.contains(&outside), "held from the start: {pin:?}");
    r.core
        .clone()
        .set_up_signing(env.clone(), crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[0]["door"], false, "{ready:?}");
    let why = ready[0]["why"].as_str().unwrap_or_default();
    assert!(why.contains("reads its options from"), "{why}");
    assert!(r.core.tools.sandbox.mask().pin.contains(&outside));
    assert!(presets(&r.core).is_empty());
    assert!(!cached(&g));

    relaunched(&g);
    let alias = base.join("w/alias.conf");
    std::fs::hard_link(g.home.join("gpg-agent.conf"), &alias).unwrap();
    r.core
        .clone()
        .set_up_signing(env.clone(), crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[1]["door"], false, "{ready:?}");
    let why = ready[1]["why"].as_str().unwrap_or_default();
    assert!(why.contains("hard links"), "{why}");
    assert!(presets(&r.core).is_empty());
    assert!(!cached(&g));

    std::fs::remove_file(&alias).unwrap();
    r.core
        .clone()
        .set_up_signing(env, crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[2]["door"], true, "the control: {ready:?}");
    assert!(cached(&g), "the door opened and the start's preset was set");
}

/// Review l9fix r2's B1: an agent that names no `--homedir` reads the home of its own `GNUPGHOME`,
/// which need not be the one gpg names for a job (systemd's `--supervised` agent answers on the
/// same socket whichever home it reads). Here the agent reads a copy of the home, `y`, and answers
/// where gpg looks for the home it names (that home's socket directory leads to the agent's);
/// gpg's home has its public key but not the key files, so it is not shown to be the agent's: no
/// door and no preset, as the pins and the vetting would hold the wrong home's files.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_reading_another_home_than_the_one_gpg_names_gets_no_door() {
    if !can_run() {
        return;
    }
    /// The agent reading `y` stopped, and the link to its socket directory removed, when dropped.
    struct Split {
        y: PathBuf,
        link: PathBuf,
    }
    impl Drop for Split {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.link);
            for args in [&["--kill", "gpg-agent"][..], &["--remove-socketdir"][..]] {
                let _ = Command::new("gpgconf")
                    .env("GNUPGHOME", &self.y)
                    .args(args)
                    .output();
            }
        }
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    let y = base.join("y");
    let out = Command::new("cp")
        .args(["-a", "--"])
        .arg(&g.home)
        .arg(&y)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let socketdir = |home: &Path| {
        let out = Command::new("gpgconf")
            .env("GNUPGHOME", home)
            .args(["--list-dirs", "socketdir"])
            .output()
            .unwrap();
        PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
    };
    let link = socketdir(&g.home);
    assert_ne!(
        link,
        socketdir(&y),
        "the two homes have sockets of their own"
    );
    g.ok("gpgconf", &["--kill", "gpg-agent"]);
    g.ok("gpgconf", &["--remove-socketdir"]);
    let split = Split {
        y: y.clone(),
        link: link.clone(),
    };
    // The agent as systemd's would start: no --homedir, its home its own GNUPGHOME.
    let out = Command::new("gpg-agent")
        .env("GNUPGHOME", &y)
        .arg("--daemon")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    std::os::unix::fs::symlink(socketdir(&y), &link).unwrap();
    for e in std::fs::read_dir(g.home.join("private-keys-v1.d")).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    let listed = g.ok("gpg", &["--with-colons", "--list-secret-keys", &g.fpr]);
    assert!(
        listed.contains("\nsec:") || listed.starts_with("sec:"),
        "the agent holds the key: {listed}"
    );

    let r = rig(dir, base.clone(), &g.fpr, vec![]);
    let env = r.env(&g);
    r.core
        .clone()
        .set_up_signing(env, crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[0]["door"], false, "{ready:?}");
    let why = ready[0]["why"].as_str().unwrap_or_default();
    assert!(why.contains("is not in the GnuPG home gpg names"), "{why}");
    assert!(presets(&r.core).is_empty());
    assert!(
        !cached(&g),
        "nothing preset into the agent reading another home"
    );
    drop(split);
}

/// Review l9fix r3's B1: a key whose primary is kept elsewhere (`sec#`, its key file in no home)
/// and that signs with a subkey the agent holds still gets its door: the home is shown by the
/// part the agent holds, not refused for the one it has not got.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_whose_primary_is_kept_elsewhere_signs_through_its_held_subkey() {
    if !can_run() {
        return;
    }
    let (dir, base) = base();
    let g = gnupg(&dir);
    g.ok(
        "gpg",
        &[
            "--batch",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--quick-add-key",
            g.fpr.as_str(),
            "ed25519",
            "sign",
            "1d",
        ],
    );
    std::fs::remove_file(
        g.home
            .join("private-keys-v1.d")
            .join(format!("{}.key", g.sign)),
    )
    .unwrap();
    let listing = g.ok(
        "gpg",
        &[
            "--with-colons",
            "--with-keygrip",
            "--list-secret-keys",
            &g.fpr,
        ],
    );
    let parts = crate::signing::parts_of(&listing, &g.fpr).unwrap();
    assert_eq!(parts.sign.len(), 2, "{listing}");
    assert_eq!(
        parts.held.len(),
        1,
        "the primary is kept elsewhere: {listing}"
    );
    assert!(!parts.held.contains(&g.sign), "{listing}");

    let r = rig(dir, base.clone(), &g.fpr, vec![]);
    let env = r.env(&g);
    r.core
        .clone()
        .set_up_signing(env, crate::sandbox::private_dirs())
        .await;
    let ready = rows(&r.core, "signing.ready");
    assert_eq!(ready[0]["door"], true, "{ready:?}");
}

//! Two hundred jobs at once, the default cap, with the real `theseusd` and real job wrappers (issue 7): one turn starts
//! them all, `health` is asked all the while on connections of its own, the job past the cap is refused by name, and all
//! of them then end in the same moment. Its figures are for a quiet machine, so it runs by hand:
//! `cargo nextest run -p theseusd --test job_cap --run-ignored only --no-capture`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::{table, Daemon, FAKE_OP};
use serde_json::{json, Value};

const CAP: usize = 200;
/// The most one `health` may take while two hundred jobs start, stand or end.
const PROMPT: Duration = Duration::from_millis(1000);

/// A job that waits, asleep in one `read`, until the gate opens: no process of its own beside the shell.
fn waiting() -> Value {
    json!({"argv": ["bash", "-c", "read -r _ < gate; echo done"], "background": true})
}

struct Rig {
    dir: tempfile::TempDir,
    model: FakeModel,
    _daemon: Daemon,
}

fn rig() -> Rig {
    let model = FakeModel::start(|prompt| match prompt {
        "Start them" => (0..CAP).map(|_| ("proc_run", waiting())).collect(),
        "One more" => vec![("proc_run", waiting())],
        _ => vec![],
    });
    let dir = tempfile::tempdir().unwrap();
    let path = |p: &str| dir.path().join(p);
    for d in ["bin", "projects", "state"] {
        std::fs::create_dir_all(path(d)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path("bin/op"), FAKE_OP).unwrap();
    std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let mut t: toml::Table = common::safe_note(&theseusd, &path("projects"), 100.0)
        .parse()
        .unwrap();
    table(&mut t, "model").insert("api_base".into(), model.base.clone().into());
    for (_, p) in table(&mut t, "providers").iter_mut() {
        let p = p.as_table_mut().unwrap();
        p.insert("api_base".into(), model.base.clone().into());
    }
    table(&mut t, "policy").insert("enforcement".into(), "notify".into());
    // The cap is the one a config that names none has.
    table(&mut t, "tools").remove("max_jobs");
    std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(path("projects/gate"))
        .status();
    assert!(made.unwrap().success());
    let log = std::fs::File::create(path("theseusd.log")).unwrap();
    let daemon = Daemon::spawn(
        std::process::Command::new(&theseusd)
            .arg("--config")
            .arg(path("config.toml"))
            .arg("--state-dir")
            .arg(path("state"))
            .arg("--socket")
            .arg(path("sock"))
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    path("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
            .env_remove("THESEUS_OP_TOKEN_FILE")
            .env_remove("THESEUS_CONFIG")
            .env_remove("THESEUS_STATE_DIR")
            .env_remove("THESEUS_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log),
    );
    let r = Rig {
        dir,
        model,
        _daemon: daemon,
    };
    wait(Duration::from_secs(15), "the socket", || {
        r.call("health", Value::Null).is_ok()
    });
    r
}

impl Rig {
    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, Value> {
        common::rpc::call_within(&self.path("sock"), 120, method, params)
    }

    fn say(&self, session: Option<&str>, input: &str) -> String {
        let mut p = json!({"input": input, "author": "test", "attachments": []});
        if let Some(s) = session {
            p["session_id"] = json!(s);
        }
        let res = self.call("turn.submit", p).unwrap();
        res["session_id"].as_str().unwrap().to_string()
    }

    /// The jobs whose command runs, as the cap counts them: the spool's pid files.
    fn running(&self) -> usize {
        std::fs::read_dir(self.path("state/spool/pids")).map_or(0, |d| d.flatten().count())
    }
}

fn wait(bound: Duration, what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < bound, "no {what} in {bound:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `health` asked every 20 ms on a connection of its own, each answer's time kept under the phase it was asked in.
struct Asker {
    phase: Arc<Mutex<Option<&'static str>>>,
    kept: Arc<Mutex<Vec<(&'static str, Duration)>>>,
    thread: std::thread::JoinHandle<()>,
}

impl Asker {
    fn start(sock: &Path) -> Self {
        let phase = Arc::new(Mutex::new(Some("before")));
        let kept: Arc<Mutex<Vec<_>>> = Arc::default();
        let (p, k, sock) = (phase.clone(), kept.clone(), sock.to_path_buf());
        let thread = std::thread::spawn(move || loop {
            let Some(now) = *p.lock().unwrap() else { break };
            let began = Instant::now();
            common::rpc::call_within(&sock, 60, "health", Value::Null).expect("health answers");
            k.lock().unwrap().push((now, began.elapsed()));
            std::thread::sleep(Duration::from_millis(20));
        });
        Self {
            phase,
            kept,
            thread,
        }
    }

    fn now(&self, phase: &'static str) {
        *self.phase.lock().unwrap() = Some(phase);
    }

    /// The times, in the order asked.
    fn end(self) -> Vec<(&'static str, Duration)> {
        *self.phase.lock().unwrap() = None;
        self.thread.join().expect("every health was answered");
        Arc::try_unwrap(self.kept).unwrap().into_inner().unwrap()
    }
}

fn spread(kept: &[(&'static str, Duration)], phase: &str) -> Duration {
    let mut ms: Vec<f64> = kept
        .iter()
        .filter(|(p, _)| *p == phase)
        .map(|(_, d)| d.as_secs_f64() * 1000.0)
        .collect();
    ms.sort_by(f64::total_cmp);
    assert!(!ms.is_empty(), "no health was asked in {phase}");
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    println!(
        "health {phase:>9}: {:4} asked, median {:6.1} ms, p95 {:6.1}, slowest {:6.1}, fastest {:5.1}",
        ms.len(),
        at(0.5),
        at(0.95),
        at(1.0),
        at(0.0)
    );
    Duration::from_secs_f64(at(1.0) / 1000.0)
}

#[test]
#[ignore = "two hundred processes and their times: a quiet machine, by hand"]
fn two_hundred_jobs_at_once_and_health_answers_all_the_while() {
    let r = rig();
    let asker = Asker::start(&r.path("sock"));
    std::thread::sleep(Duration::from_secs(3));

    asker.now("starting");
    let began = Instant::now();
    let sid = r.say(None, "Start them");
    wait(Duration::from_secs(60), "two hundred jobs", || {
        r.running() == CAP
    });
    println!(
        "{CAP} jobs run {:.1} s after the message",
        began.elapsed().as_secs_f64()
    );

    asker.now("standing");
    std::thread::sleep(Duration::from_secs(5));
    r.say(Some(&sid), "One more");
    assert_eq!(r.running(), CAP, "the job past the cap started");

    asker.now("ending");
    let began = Instant::now();
    // Opened for writing and closed: every reader's `read` ends at once.
    drop(
        std::fs::OpenOptions::new()
            .write(true)
            .open(r.path("projects/gate"))
            .unwrap(),
    );
    wait(Duration::from_secs(60), "end of the jobs", || {
        r.running() == 0
    });
    println!(
        "all had ended {:.1} s after the gate opened",
        began.elapsed().as_secs_f64()
    );
    std::thread::sleep(Duration::from_secs(3));

    asker.now("after");
    std::thread::sleep(Duration::from_secs(3));
    let kept = asker.end();
    for phase in ["before", "starting", "standing", "ending", "after"] {
        let slowest = spread(&kept, phase);
        assert!(slowest < PROMPT, "{phase}: a health took {slowest:?}");
    }

    let requests = r.model.requests();
    let told = requests
        .iter()
        .any(|q| q.to_string().contains("200 jobs are already running"));
    assert!(told, "the refusal by name reached no request");
}

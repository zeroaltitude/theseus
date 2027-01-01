//! One journey across every surface on a real daemon (theseus-ypnxt.8, theseus-h9tu1): the owner
//! starts a task in the Discord DM and another from the CLI; both appear, ask, are answered from a
//! surface other than the one that shows them, are joined, paused, end, and are found again.
//!
//! The daemon is this build's. The model is the scripted `theseus-sim fake-model` (a child), Discord
//! the in-process stand-in (its REST and its gateway), the CLI the real `theseus`, and a bare
//! protocol client watches the work board for how fast a change arrives. Every time is taken from
//! one clock, the rig's.
//!
//! What this file does not run: the herdr steps (a tab per task, `blocked` while one asks, marked
//! done at the end). The scripted herdr is a model inside `crates/theseus/tests/herdr_up.rs`, and a
//! real herdr (a scratch one, with its own socket and config) ran them on 2026-10-18 (the notes of
//! theseus-h9tu1). The chat's `/task new` is typed into the real TUI on a terminal of a private tmux
//! server (`a_task_started_in_the_chat_has_a_short_id_and_a_title`).
//!
//! The steps another row builds are ignored tests that assert that row's contract and name the
//! row that removes the ignore (CLOUD_TASK.md, contract C8).

mod common;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{table, Served};
use serde_json::{json, Value};
use theseus_sim::fake_discord::{
    FakeDiscord, FakeThread, Guild, Msg, Pressed, Typed, BOT_ID, DEFAULT_GUILD,
};
use theseus_sim::Busy;

const ANA: u64 = 900_000_000_000_000_101;
const LAB: u64 = 900_000_000_000_000_010;
/// Ana's DM with the bot: the stand-in's channel for a DM is the user's id plus one.
const DM: u64 = ANA + 1;
const KEY_VAR: &str = "THESEUS_JOURNEY_TEST_KEY";
const QUAY: &str = "Survey the north quay.";
const GULLS: &str = "Count the gulls";
const PAUSE: &str = "\u{23f8}\u{fe0f}";
const RESUME: &str = "\u{25b6}\u{fe0f}";

/// The scripted model. The DM's request starts the quay task, which asks which pace, then waits on a
/// model call held at the `join` gate (a working task the owner joins), then looks at a file and, at
/// the loop boundary after it, takes what he said (with no word of his it counts). The join's reply
/// runs a job that waits for the `pause` gate (a working task the owner pauses). The CLI's task asks
/// once and ends. A task's prompt quotes the message that started it, and the stand-in matches on a
/// turn's last plain text, so the DM's own turn is the one that begins `[Discord DM`. The gates are
/// files the test creates: a wait for one is in the daemon's job or in the stand-in's answer, not
/// in a timer, so a slow machine moves no window. The join's wait is the model's and not a job's:
/// a job a second old gives way to a waiting message (`STEER_AFTER`), and its end then comes out
/// of the script's order.
fn rules(gates: &std::path::Path) -> Value {
    let ask = |q: &str| {
        json!({"calls": [{"name": "owner_ask", "input": {"question": q, "default": 1, "options":
            [{"label": "Careful"}, {"label": "Quick"}, {"label": "Skip it"}]}}]})
    };
    let wait_for = |gate: &str| {
        // Ends on the gate, on its directory gone (the test ended), or in 300 s (a test killed
        // outright leaves the directory): a job never outlives its test (theseus-ynfq9).
        let d = gates.display();
        // `{gate}.up` says the job is running, for a test that must not act before it is.
        let script = format!(
            "touch {d}/{gate}.up; n=0; while [ ! -e {d}/{gate} ] && [ -d {d} ] && [ $n -lt 6000 ]; \
             do sleep 0.05; n=$((n+1)); done"
        );
        json!({"calls": [{"name": "proc_run", "input": {"argv": ["sh", "-c", script],
            "timeout_secs": 600}}]})
    };
    let look = json!({"calls": [{"name": "fs_stat", "input": {"path": gates}}]});
    json!([
        {"when": "[Discord DM", "steps": [
            {"calls": [{"name": "task_create", "input": {"brief": QUAY,
                "notify_done": true, "arrangement": {"pieces": [
                    {"quote": "Please start a quay task to survey the north quay.", "role": "objective"}]}}}]},
            {"text": "Started the quay survey."}]},
        {"when": "Skip berth nine", "steps": [
            wait_for("pause"),
            {"text": "Noted: berth nine is skipped. Quay surveyed: four berths."}]},
        {"when": "Please start a quay task", "steps": [
            ask("Which pace for the quay survey?"),
            // Answered at once: a message into a turn is answered beside it from a request of
            // that turn whose answer has begun.
            look.clone(),
            {"calls": look["calls"], "gate": gates.join("join")},
            {"text": "Berths counted."}]},
        {"when": GULLS, "steps": [
            ask("Which gulls first?"),
            {"text": "Gulls counted: nine."}]}
    ])
}

/// `theseus-sim fake-model` as a child, killed when dropped. It writes each request it gets to
/// `<dir>/requests`.
struct Model {
    child: Child,
    base: String,
}

impl Model {
    fn start(dir: &std::path::Path) -> Self {
        let sim = common::sim_bin();
        let rules_path = dir.join("rules.json");
        std::fs::create_dir_all(dir.join("gates")).unwrap();
        std::fs::write(&rules_path, rules(&dir.join("gates")).to_string()).unwrap();
        let mut child = Command::new(sim)
            .args(["fake-model", "--addr", "127.0.0.1:0", "--dump"])
            .arg(dir.join("requests"))
            .arg("--rules")
            .arg(&rules_path)
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawning theseus-sim fake-model (build -p theseus-sim first)");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let base = line
            .trim()
            .strip_prefix("fake model on ")
            .unwrap_or_else(|| panic!("fake-model said {line:?}"))
            .to_string();
        Self { child, base }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// ana owns the guild; `#lab` is private to her.
fn guild() -> Guild {
    Guild::new(DEFAULT_GUILD, (ANA, "ana")).private_channel(LAB, "lab", &[ANA])
}

fn bindings() -> String {
    format!(
        "guild_id = \"{DEFAULT_GUILD}\"\nprivate = true\n\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\nprivate = true\n\
         [[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n"
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// Whether `elapsed` keeps a time bound of `limit_ms`. Every bound here is a latency promise about the
/// product, so on a machine that gives each thread a third of a core it is held in proportion (`Busy`:
/// asked how slowly a thread gets its turn when a bound is passed, at most 10 times), and on a quiet
/// machine it is the brief's number exactly (theseus-20). `THESEUS_JOURNEY_SLOWDOWN` (default unset)
/// replaces the measured factor with a given one, to show the order of things held while their latency
/// did not.
fn kept(busy: &Busy, elapsed: Duration, limit_ms: u64) -> bool {
    let limit = Duration::from_millis(limit_ms);
    match std::env::var("THESEUS_JOURNEY_SLOWDOWN")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        Some(k) => elapsed <= limit * k,
        None => busy.keeps(elapsed, limit),
    }
}

/// How long `f` took to become true, polled every 5 ms; it fails the test past `limit_ms`.
fn within(what: &str, limit_ms: u64, mut f: impl FnMut() -> bool) -> u64 {
    let busy = Busy::when_late();
    let t0 = Instant::now();
    loop {
        if f() {
            return t0.elapsed().as_millis() as u64;
        }
        assert!(
            kept(&busy, t0.elapsed(), limit_ms),
            "no {what} within {limit_ms} ms ({busy})"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A bare protocol client on `work.watch`: when each `work.changed` was committed (its `at_ms`) and
/// when this client read it, both on the machine's clock.
struct Watcher {
    seen: Arc<Mutex<Vec<(u64, u64)>>>,
}

impl Watcher {
    fn start(sock: PathBuf) -> Self {
        let seen: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
        let log = seen.clone();
        let mut s = UnixStream::connect(&sock).unwrap();
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": "work.watch",
            "params": {"interactive": false}});
        s.write_all(format!("{req}\n").as_bytes()).unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(&mut s).lines() {
                let Ok(line) = line else { return };
                let at = now_ms();
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v["method"] == "work.changed" {
                    if let Some(c) = v["params"]["at_ms"].as_u64() {
                        log.lock().unwrap().push((c, at));
                    }
                }
            }
        });
        Self { seen }
    }

    /// The receipts' delays in ms, sorted.
    fn delays(&self) -> Vec<u64> {
        let mut d: Vec<u64> = self
            .seen
            .lock()
            .unwrap()
            .iter()
            .map(|(c, r)| r.saturating_sub(*c))
            .collect();
        d.sort_unstable();
        d
    }
}

struct Rig {
    s: Served,
    fake: Arc<FakeDiscord>,
    clock: Instant,
    scratch: tempfile::TempDir,
    _model: Model,
    /// Each step's name and the rig's clock when it ended, in ms.
    timeline: Mutex<Vec<(String, u64)>>,
}

impl Rig {
    fn new() -> Self {
        let fake = FakeDiscord::start_with_gateway();
        fake.set_guild(guild());
        let gateway = fake.gateway().unwrap().addr.clone();
        let scratch = tempfile::tempdir().unwrap();
        let model = Model::start(scratch.path());
        let (base, rest) = (model.base.clone(), fake.addr.clone());
        let s = Served::start_with(
            |dir| {
                std::fs::create_dir_all(dir.join("state")).unwrap();
                std::fs::write(dir.join("state/bindings.toml"), bindings()).unwrap();
            },
            move |t| {
                table(t, "model").insert("api_base".into(), base.clone().into());
                for (_, p) in table(t, "providers").iter_mut() {
                    p.as_table_mut()
                        .unwrap()
                        .insert("api_base".into(), base.clone().into());
                }
                for (_, v) in table(t, "secrets").iter_mut() {
                    *v = format!("env:{KEY_VAR}").into();
                }
                let d = table(t, "discord");
                d.insert("enabled".into(), true.into());
                d.insert("rest_proxy".into(), rest.into());
                d.insert("gateway_proxy".into(), format!("ws://{gateway}").into());
                d.insert("ping_window_secs".into(), 0.into());
                d.insert("forum".into(), true.into());
                d.insert("task_channels".into(), true.into());
                d.insert("live_board".into(), true.into());
                // The journey walks the DM's own board, reports and pointers; the task home that holds
                // them by default since theseus-xlxp4 has its own tests (theseus-discord tests_task_home).
                d.insert("task_home".into(), "".into());
                table(t, "places").insert("owner".into(), vec![format!("discord:{ANA}")].into());
            },
            |cmd| {
                cmd.env(KEY_VAR, "tv-journey-test-6e1a");
            },
        );
        Self {
            s,
            fake,
            clock: Instant::now(),
            scratch,
            _model: model,
            timeline: Mutex::default(),
        }
    }

    /// Note that step `name` ended now.
    fn mark(&self, name: &str) {
        let t = self.clock.elapsed().as_millis() as u64;
        eprintln!("[{t:>6} ms] {name}");
        self.timeline.lock().unwrap().push((name.into(), t));
    }

    fn cli(&self, args: &[&str]) -> (i32, String, String) {
        self.cli_in(args, "")
    }

    /// `theseus` as the owner's own terminal runs it (theseus-5rvss): the daemon labels an answer
    /// from a process with no controlling terminal as an agent's, and these answers are the
    /// owner's. Its output is the terminal's one stream.
    fn cli_on_a_terminal(&self, args: &[&str]) -> (i32, String, String) {
        let bin = common::cli_bin();
        let mut argv = vec![
            bin.display().to_string(),
            "--socket".into(),
            self.s.path("sock").display().to_string(),
        ];
        argv.extend(args.iter().map(|a| a.to_string()));
        let xdg = self.s.path("xdg-state").display().to_string();
        let (code, out) = common::terminal::on_a_terminal(
            &argv,
            &[
                ("XDG_STATE_HOME", &xdg),
                ("COLUMNS", "200"),
                ("NO_COLOR", "1"),
            ],
        );
        (code, out, String::new())
    }

    fn cli_in(&self, args: &[&str], stdin: &str) -> (i32, String, String) {
        let bin = common::cli_bin();
        let mut child = Command::new(bin)
            .arg("--socket")
            .arg(self.s.path("sock"))
            .args(args)
            .env("XDG_STATE_HOME", self.s.path("xdg-state"))
            .env("COLUMNS", "200")
            .env("NO_COLOR", "1")
            .env_remove("THESEUS_SESSION")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// The tasks `task.list` holds.
    fn tasks(&self) -> Vec<Value> {
        let l = self.s.call("task.list", json!({})).unwrap();
        l["tasks"].as_array().cloned().unwrap_or_default()
    }

    fn task(&self, title: &str) -> Option<Value> {
        self.tasks().into_iter().find(|t| t["title"] == title)
    }

    /// The short id of the task titled `title`, once it exists.
    fn short(&self, title: &str) -> String {
        within(&format!("task {title}"), 10_000, || {
            self.task(title).is_some()
        });
        self.task(title).unwrap()["short"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// The work board's view of the task with this short id.
    fn view(&self, short: &str) -> Value {
        let w = self
            .s
            .call("work.watch", json!({"interactive": false}))
            .unwrap();
        w["views"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["kind"] == "task" && v["id"].as_str().is_some_and(|i| i.ends_with(short)))
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// The quay task's history as a failure reads it: each node cut to a line, oldest first, so that a
    /// report that is not the one the script gives says what the task was shown, and in what order.
    fn quay_history_words(&self) -> String {
        let Some(task) = self.task(QUAY) else {
            return "no quay task".into();
        };
        let session = task["task_id"].as_str().unwrap_or_default().to_string();
        let Ok(h) = self
            .s
            .call("session.history", json!({"session_id": session}))
        else {
            return "no history".into();
        };
        h["nodes"]
            .as_array()
            .map(|nodes| {
                nodes
                    .iter()
                    .map(|n| {
                        format!(
                            "{} {} {} bytes {}",
                            n["kind"].as_str().unwrap_or("?"),
                            n["author"].as_str().unwrap_or(""),
                            n["bytes"],
                            n["detail"]
                                .to_string()
                                .chars()
                                .take(100)
                                .collect::<String>()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n  ")
            })
            .unwrap_or_else(|| h.to_string())
    }

    /// Whether the job or the model call that waits for gate `name` has started.
    fn gate_is_waited_for(&self, name: &str) -> bool {
        self.scratch
            .path()
            .join("gates")
            .join(format!("{name}.up"))
            .exists()
    }

    /// How many requests the model has been sent that carry `words`.
    fn requests_with(&self, words: &str) -> usize {
        std::fs::read_dir(self.scratch.path().join("requests"))
            .unwrap()
            .flatten()
            .filter(|f| std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains(words)))
            .count()
    }

    /// Open a gate the script waits at.
    fn open_gate(&self, name: &str) {
        std::fs::write(self.scratch.path().join("gates").join(name), "").unwrap();
    }

    fn bot_messages(&self) -> Vec<Msg> {
        self.fake
            .all_messages()
            .into_iter()
            .filter(|m| m.author == BOT_ID.to_string())
            .collect()
    }

    /// The messages the binding wrote as a turn's fold, by its own record: the Discord ledger's
    /// rows whose key (`part`) is `<turn>:fold`, the lane's key for that message (issue 56).
    fn fold_ids(&self) -> BTreeSet<String> {
        let t = common::rpc::call(
            &self.s.path("sock"),
            "ledger.tail",
            json!({"n": 5000, "kind": "discord.message.out"}),
        )
        .expect("the Discord ledger's rows");
        t["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| {
                r["data"]["part"]
                    .as_str()
                    .is_some_and(|p| p.ends_with(":fold"))
            })
            .filter_map(|r| r["data"]["message_id"].as_str().map(str::to_string))
            .collect()
    }

    /// The bot's message whose first text holds `needle`, as it reads now.
    fn latest(&self, needle: &str) -> Option<Msg> {
        self.bot_messages()
            .into_iter()
            .find(|m| m.versions[0].contains(needle))
    }

    /// The pinned task board in the DM, as it reads now.
    fn board(&self) -> String {
        self.fake
            .messages(DM)
            .into_iter()
            .find(|m| m.pinned)
            .and_then(|m| m.versions.last().cloned())
            .unwrap_or_default()
    }

    /// The forum post of the task with this short id.
    fn post(&self, short: &str) -> Option<FakeThread> {
        self.fake
            .threads()
            .into_iter()
            .find(|t| t.name.contains(short))
    }

    /// The task's post, once made: a fast host shows the task's question before its post is made
    /// (theseus-ihu7l).
    fn post_made(&self, short: &str) -> FakeThread {
        within(&format!("the post of {short}"), 8000, || {
            self.post(short).is_some()
        });
        self.post(short).unwrap()
    }

    /// A post's card, its first message, as it reads now.
    fn card(&self, post: &FakeThread) -> String {
        self.fake
            .messages(post.id)
            .first()
            .and_then(|m| m.versions.last().cloned())
            .unwrap_or_default()
    }

    /// The card of a question, by a word in it.
    fn question_card(&self, word: &str) -> Option<Msg> {
        self.bot_messages()
            .into_iter()
            .find(|m| m.versions[0].contains('❓') && m.versions[0].contains(word))
    }

    /// Type as ana, once the binding has connected to the gateway.
    fn say(&self, channel: Option<u64>, text: &str) {
        within("the binding on the gateway", 20_000, || {
            self.fake
                .say(&Typed {
                    user: ANA,
                    name: "ana",
                    channel,
                    content: text,
                    file: None,
                })
                .is_ok()
        });
    }

    /// The question id `theseus tasks` prints under the task with this short id.
    fn answer_id(&self, short: &str) -> Option<String> {
        let (_, out, _) = self.cli(&["tasks"]);
        let mut lines = out.lines().skip_while(|l| !l.contains(short));
        lines.next()?;
        lines
            .next()?
            .split("theseus answer ")
            .nth(1)?
            .split_whitespace()
            .next()
            .map(String::from)
    }

    /// The board's row of a task: its line, with the heading of the section it is under.
    fn board_row(&self, short: &str) -> Option<(String, String)> {
        let mut heading = String::new();
        for line in self.board().lines() {
            if line.starts_with("**<") && line.ends_with("**") {
                heading = line.trim_matches('*').to_string();
            }
            if line.contains(short) {
                return Some((heading, line.to_string()));
            }
        }
        None
    }

    /// The heading of the board section a task's row is under.
    fn board_section(&self, short: &str) -> Option<String> {
        let mut heading = None;
        for line in self.board().lines() {
            if line.starts_with("**<") && line.ends_with("**") {
                heading = Some(line.trim_matches('*').to_string());
            }
            if line.contains(short) {
                return heading;
            }
        }
        None
    }
}

fn started_short(out: &str) -> String {
    out.split_whitespace().nth(1).unwrap().to_string()
}

fn p95(sorted: &[u64]) -> u64 {
    sorted
        .get((sorted.len() * 95).div_ceil(100).saturating_sub(1))
        .copied()
        .unwrap_or(0)
}

/// Discord's small grey subtext prefix. It used to mark incidental text and nothing else, which is
/// why `interrupts` could read it as "created silent"; since theseus-sju2s (S24-1, every tool line
/// small and grey) a tool activity line carries it too, so the prefix alone no longer says what a
/// line is.
const SUBTEXT: &str = "-# ";

/// The marks a tool activity line starts with after `SUBTEXT`: one per state a call passes through
/// (`render::step::tool_lines`), and nothing else. Each is a `ToolState` mark that appears nowhere
/// else in subtext, which is what lets the mark alone tell tool activity from a pointer. The fold
/// line's ellipsis is deliberately NOT here, because it is punctuation rather than a mark: see
/// `is_tool_fold`.
const TOOL_MARKS: [&str; 9] = ["▫️", "⏳", "⏸️", "✅", "❌", "🚫", "⏹️", "👍", "👎"];

/// The other line `render::step::tool_lines` writes: `-# … N earlier call(s)`, standing in for the
/// calls a message had no room for, with the folded calls' notices after it when there are any
/// (`render/step.rs:221`). It is matched by its whole shape, and must be: a bare leading `…` does
/// not say "tool", because two production paths write subtext that begins with one and neither is
/// tool activity -- `horizon::clip_to`'s ``-# …cut; `theseus agenda` has the rest``
/// (`render/horizon.rs:374`) and the thinking fold's `-# … (N more characters)` tail
/// (`render/process.rs:328`). The direction of that mistake is what makes it worth a function: a
/// tool mark this misses fails CLOSED (the line is held to silence, the journey goes red and says
/// so), while a notice wrongly read as tool activity fails OPEN -- it is exempted from the silent
/// rule below and its silence quietly stops being asserted, with nothing to say it stopped.
fn is_tool_fold(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix("… ") else {
        return false;
    };
    let tail = after.trim_start_matches(|c: char| c.is_ascii_digit());
    tail.len() < after.len() && tail.starts_with(" earlier call(s)")
}

/// The head of a turn's folded steps (issue 56, `render/fold.rs`), the default layout: one closed
/// line per turn that counts the turn's calls -- `N step(s): <families>`, after the thinking's
/// `💭 thought for N s · ` or `💭 thinking · ` when the turn thought. Text alone never makes a
/// message a fold: the model can write these very bytes in an answer, and a notice can quote
/// them. `kind` asks this only of a message the binding's own record says is a fold.
fn is_steps_fold(rest: &str) -> bool {
    let rest = ["💭 thinking · "]
        .into_iter()
        .find_map(|p| rest.strip_prefix(p))
        .or_else(|| {
            let after = rest.strip_prefix("💭 thought for ")?;
            let tail = after.trim_start_matches(|c: char| c.is_ascii_digit());
            (tail.len() < after.len()).then_some(())?;
            tail.strip_prefix(" s · ")
        })
        .unwrap_or(rest);
    let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    tail.len() < rest.len() && (tail.starts_with(" step: ") || tail.starts_with(" steps: "))
}

/// What kind of interrupt a bot message is: `kind_of` its first words, except that a message the
/// binding wrote as a turn's fold (`fold`: the Discord ledger's row for it names the key
/// `<turn>:fold`, the lane's own record of what it wrote there) whose text has the fold's head is
/// tool activity. Both, never one: a fold's provenance with other text, or the fold's text in a
/// message that is no fold (an answer or a notice that begins with it), is whatever `kind_of` says.
fn kind(text: &str, fold: bool) -> &'static str {
    let folded = fold && text.strip_prefix(SUBTEXT).is_some_and(is_steps_fold);
    if folded {
        "tool"
    } else {
        kind_of(text)
    }
}

/// Of the bot's first texts, each with whether its record says it is a fold and whether it was
/// created silent: how many are tool activity, and how many of those rang.
fn tool_activity(lines: &[(&str, bool, bool)]) -> (usize, usize) {
    let tools: Vec<&(&str, bool, bool)> = lines
        .iter()
        .filter(|(t, fold, _)| kind(t, *fold) == "tool")
        .collect();
    let rang = tools.iter().filter(|(_, _, silent)| !silent).count();
    (tools.len(), rang)
}

/// Every bot message as one block, for a failure to be read against: it is the dump each of the
/// `h9tu1 3` assertions prints, so they all show the same picture of the run.
fn dump(all: &[Msg]) -> String {
    all.iter()
        .map(|m| {
            format!(
                "#{} ch{} t{} silent={} v{}: {}",
                m.id,
                m.channel,
                m.created_ms,
                m.silent(),
                m.versions.len(),
                m.versions[0].chars().take(60).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What kind of interrupt a bot message is, by its first words. `"tool"` is last before the
/// fallback on purpose: it takes only what used to fall through to `"chat"`, so what counts as a
/// question, a finish or a failure here is exactly what counted before.
fn kind_of(text: &str) -> &'static str {
    if text.contains('❓') {
        "question"
    } else if text.starts_with("📋 **") && text.contains("** is done") {
        "finish"
    } else if (text.contains('❌') && text.contains("Task")) || text.contains("** did not finish: ")
    {
        "failure"
    } else if text
        .strip_prefix(SUBTEXT)
        .is_some_and(|rest| TOOL_MARKS.iter().any(|m| rest.starts_with(m)) || is_tool_fold(rest))
    {
        "tool"
    } else {
        "chat"
    }
}

/// The journey: the rig, the two tasks, and each step's measurements (ms, by name) for the report.
struct Journey {
    r: Rig,
    watcher: Watcher,
    quay: String,
    gulls: String,
    post: Option<FakeThread>,
    ms: std::collections::BTreeMap<&'static str, u64>,
    /// What the surfaces showed at the steps, for the script's report.
    captures: std::collections::BTreeMap<&'static str, String>,
}

impl Journey {
    fn post(&self) -> &FakeThread {
        self.post.as_ref().expect("step 2 found the post")
    }

    /// Step 1, start: the DM's request starts the quay task; the CLI starts the gulls task.
    fn start() -> Self {
        let r = Rig::new();
        let watcher = Watcher::start(r.s.path("sock"));
        r.say(None, "Please start a quay task to survey the north quay.");
        // The CLI's task goes to the owner's Home, which is the DM's conversation once it exists.
        let quay = r.short(QUAY);
        let (code, out, err) = r.cli(&["task", "start", GULLS]);
        assert_eq!(code, 0, "step 1: theseus task start: {err}");
        let gulls = started_short(&out);
        for s in [&quay, &gulls] {
            assert_eq!(s.len(), 6, "step 1: a short id of six characters: {s}");
        }
        r.mark("1 start");
        Self {
            r,
            watcher,
            quay,
            gulls,
            post: None,
            ms: Default::default(),
            captures: Default::default(),
        }
    }

    /// Step 2, appear: each task is in `theseus tasks`, and the quay task has its forum post, its card
    /// and its row on the pinned board, each within 2 s (2.5 s for the board, which is edited at
    /// most once in `BOARD_EVERY`, 2 s, so a row can follow an edit by just over that).
    fn appear(&mut self) {
        let (r, quay, gulls) = (&self.r, &self.quay, &self.gulls);
        let cli = within("both tasks in theseus tasks", 2000, || {
            let (_, out, _) = r.cli(&["tasks"]);
            out.contains(quay) && out.contains(gulls)
        });
        let post = within("the quay task's forum post", 2000, || {
            r.post(quay).is_some()
        });
        let card = within("its card", 2000, || {
            r.post(quay).is_some_and(|p| r.card(&p).contains(quay))
        });
        let board = within("its row on the pinned board", 2500, || {
            r.board().contains(quay)
        });
        let gulls_post = within("the gulls task's forum post", 2000, || {
            r.post(gulls).is_some()
        });
        let gulls_board = within("its row on the pinned board", 2500, || {
            r.board().contains(gulls)
        });
        self.ms
            .extend([("gulls_post", gulls_post), ("gulls_board", gulls_board)]);
        self.post = r.post(quay);
        self.ms.extend([
            ("cli", cli),
            ("post", post),
            ("card", card),
            ("board", board),
        ]);
        r.mark("2 appear");
    }

    /// Step 3, ask: both tasks have asked. The question is on the Discord card with its buttons, within
    /// 2 s of being asked, and on `theseus tasks` with its `theseus answer ID` line.
    fn ask(&mut self) {
        let r = &self.r;
        let quay_ms = within("the quay question on Discord", 8000, || {
            r.question_card("Which pace").is_some()
        });
        let gulls_ms = within("the gulls question on Discord", 8000, || {
            r.question_card("Which gulls").is_some()
        });
        for (word, short) in [("Which pace", &self.quay), ("Which gulls", &self.gulls)] {
            let card = r.question_card(word).unwrap();
            let labels: Vec<&str> = card.buttons.iter().map(|b| b.label.as_str()).collect();
            assert_eq!(
                labels,
                ["Careful", "Quick", "Skip it", "Something else"],
                "step 3: the card of {short} offers the three options and one more"
            );
            let asked = r.view(short)["question"]["asked_at_ms"].as_u64().unwrap();
            let late = card.created_ms.saturating_sub(asked);
            assert!(
                kept(&Busy::when_late(), Duration::from_millis(late), 2000),
                "step 3: the card of {short} came {late} ms after the question"
            );
            let id = r.answer_id(short).unwrap_or_else(|| {
                panic!("step 3: theseus tasks shows no `theseus answer` under {short}")
            });
            assert!(id.len() >= 4, "step 3: a question id: {id}");
        }
        within("the board's Needs you", 4000, || {
            r.board_section(&self.quay)
                .is_some_and(|s| s.contains("Needs you"))
        });
        // The status line is paced to one write in 10 s, and both tasks ask within a second of
        // starting, so it goes from nothing to "needs you" (a task's moment of "running" is too
        // short to catch).
        let presence = within("presence reading needs you", 15_000, || {
            r.fake.gateway_state().is_some_and(|g| {
                g.presences
                    .iter()
                    .any(|(_, p)| p.to_string().contains("needs you"))
            })
        });
        self.ms.extend([
            ("quay_card", quay_ms),
            ("gulls_card", gulls_ms),
            ("presence", presence),
        ]);
        let (_, tasks, _) = r.cli(&["tasks"]);
        let card = r.question_card("Which pace").unwrap();
        self.captures.extend([
            ("theseus tasks, both asking", tasks),
            (
                "the quay question's card",
                card.versions.join("\n--- edited to ---\n"),
            ),
            ("the pinned board, both asking", r.board()),
        ]);
        r.mark("3 ask");
    }

    /// Step 4, answer elsewhere, cleared everywhere. The quay question is answered from the CLI: within
    /// 1 s the Discord card shows it answered, and the board row leaves "needs you" (the board is
    /// edited at most every 2 s, so it gets 2.5 s). 5. Join, while the quay task works through its
    /// 2.5 s window: the owner types in its post. 4 (again). The gulls question, answered by a
    /// Discord press, is cleared from the CLI.
    fn answer_and_join(&mut self) {
        let r = &self.r;
        let qid = r.answer_id(&self.quay).unwrap();
        let (code, out, err) = r.cli_on_a_terminal(&["answer", &qid, "2", "--no-wait"]);
        assert_eq!(code, 0, "step 4: theseus answer: {out}{err}");
        let card = within("the card to show the CLI's answer", 1000, || {
            r.latest("Which pace")
                .is_some_and(|m| m.versions.last().unwrap().contains("by the CLI"))
        });
        assert!(
            r.question_card("Which pace").unwrap().buttons.is_empty(),
            "step 4: the answered card has no buttons"
        );
        within(
            "step 5: the task mid-turn, where the owner joins it",
            1000,
            || r.task(QUAY).unwrap()["state"] == "running",
        );
        // `running` is true before the call is out: the words are for a turn that waits on it.
        within("the model call the owner joins", 10_000, || {
            r.gate_is_waited_for("join")
        });
        r.say(Some(self.post().id), "Skip berth nine.");
        let board = within("the board row to leave needs you", 2500, || {
            r.board_section(&self.quay)
                .is_none_or(|s| !s.contains("Needs you"))
        });
        // The gulls question, answered by a Discord press, is cleared from the CLI.
        let gid = r.answer_id(&self.gulls).unwrap();
        let gulls_q = r.question_card("Which gulls").unwrap();
        r.fake
            .press(&Pressed {
                message: &gulls_q.id,
                button: "Quick",
                user: ANA,
                name: "ana",
            })
            .unwrap();
        let cli = within("the CLI to show the press", 1000, || {
            let (_, out, _) = r.cli(&["tasks"]);
            !out.contains(&format!("theseus answer {gid}"))
        });
        let press = within("the gulls card to show the press", 1000, || {
            r.latest("Which gulls")
                .is_some_and(|m| m.versions.last().unwrap().contains("by discord:ana"))
        });
        // The core steers a message into a running task at the task's next loop, so the join waits
        // in the quay task, whose model call holds at the gate, and is in its history once it ends. It
        // is the task's own next loop and not a turn queued behind it: the report carrying the
        // join's answer (step 7) is the proof.
        assert!(
            r.latest("Berths counted").is_none(),
            "step 5: the task has not gone on without the owner's word"
        );
        // The gate opens only once the daemon holds the words: typing returns before the binding
        // has sent them, and a turn that goes on first ends without them. The owner's words into a
        // running turn are offered to it and then answered beside it, so while the call is held, a
        // model request that carries them says the offer is in.
        within("the daemon to hold the join", 10_000, || {
            r.requests_with("Skip berth nine") > 0
        });
        let beside = r.requests_with("Skip berth nine");
        let released = Instant::now();
        r.open_gate("join");
        let session = r.task(QUAY).unwrap()["task_id"]
            .as_str()
            .unwrap()
            .to_string();
        let join = within("the join in the task's history", 2000, || {
            let h =
                r.s.call("session.history", json!({"session_id": session}))
                    .unwrap();
            h.to_string().contains("Skip berth nine")
        });
        within(
            "the task's own model request carrying the join",
            2000,
            || r.requests_with("Skip berth nine") > beside,
        );
        let request = released.elapsed().as_millis() as u64;
        self.ms.extend([
            ("card_cleared", card),
            ("board_cleared", board),
            ("join", join),
            ("join_request", request),
            ("cli_cleared", cli),
            ("press_card", press),
        ]);
        r.mark("4 answer elsewhere");
        r.mark("5 join");
    }

    /// Step 6, pause and resume: a pause reaction on the card pauses the task, a play reaction resumes it.
    fn pause_and_resume(&mut self) {
        let (r, quay) = (&self.r, &self.quay);
        let post = self.post().id;
        let first = r.fake.messages(post)[0].id.clone();
        // The task must be in the job the join's answer runs before the owner pauses it. A pause that lands
        // while that answer is still on its way holds the task at the loop boundary after it, the job is
        // never run, and the resume's own note starts a turn no rule of the stand-in matches: the task
        // ended "Done." (one whole run of ten beside 64 busy loops, theseus-20, the third pass).
        within("the join's job running", 10_000, || {
            r.gate_is_waited_for("pause")
        });
        r.fake.react(ANA, post, &first, PAUSE).unwrap();
        let pause = within("the view to read paused", 1000, || {
            r.view(quay)["paused"] == true
        });
        within("the card to say paused", 4000, || {
            r.card(&r.post(quay).unwrap()).contains("paused")
        });
        r.fake.react(ANA, post, &first, RESUME).unwrap();
        let resume = within("the view to read running again", 1000, || {
            r.view(quay)["paused"] != true
        });
        r.open_gate("pause");
        self.ms.extend([("pause", pause), ("resume", resume)]);
        r.mark("6 pause and resume");
    }

    /// Step 7, end: both tasks report. The notify channel gets "📋 title is done" with the report, and the
    /// forum post ends with its done name and a tag other than its first.
    fn end(&mut self) {
        let (r, quay, gulls) = (&self.r, &self.quay, &self.gulls);
        let end = within("both tasks finished", 25_000, || {
            r.latest(&format!("**{QUAY}** is done")).is_some()
                && r.latest(&format!("**{GULLS}** is done")).is_some()
        });
        let report = r.latest(&format!("**{QUAY}** is done")).unwrap();
        let quay_text = report.versions[0].clone();
        // A report that asks nothing leaves the DM, which reads like a conversation.
        let notify = (r.fake.made_channels().into_iter())
            .find(|c| c.name == "theseus-notify")
            .map(|c| c.id.to_string());
        assert_eq!(
            Some(report.channel.clone()),
            notify,
            "step 7: reported to notify"
        );
        assert!(
            report.versions[0].contains(&format!("`…{quay}`"))
                && report.versions[0].contains("Quay surveyed: four berths."),
            "step 7: the report, with the join's answer: {}\nthe quay task's history:\n  {}",
            report.versions[0],
            r.quay_history_words()
        );
        let report = r.latest(&format!("**{GULLS}** is done")).unwrap();
        assert!(report.versions[0].contains(&format!("`…{gulls}`")));
        let post_card = r.card(&r.post(quay).unwrap());
        self.captures.extend([
            ("the quay task's report in notify", quay_text),
            (
                "the gulls task's report in notify",
                report.versions[0].clone(),
            ),
            ("the quay task's forum card at the end", post_card),
        ]);
        assert!(
            report.versions[0].contains("Gulls counted: nine."),
            "step 7: the report: {}",
            report.versions[0]
        );
        within("the post's final name and tag", 4000, || {
            let p = r.post(quay).unwrap();
            p.name.starts_with('✅') && p.tag_sets.len() >= 2 && p.tags != p.tag_sets[0]
        });
        self.ms.insert("end", end);
        r.mark("7 end");
    }

    /// Step 8, digest: `theseus digest` lists both finished tasks. 9. Find: with nothing open,
    /// `theseus tasks` shows nothing open (that it also points at the ended tasks is the ignored
    /// test below).
    fn digest_and_find(&mut self) {
        let r = &self.r;
        let (code, digest, err) = r.cli(&["digest"]);
        assert_eq!(code, 0, "step 8: {err}");
        for title in [QUAY, GULLS] {
            assert!(
                digest.contains(title) && digest.contains("reported"),
                "step 8: the digest names {title}:\n{digest}"
            );
        }
        self.captures.insert("theseus digest", digest);
        r.mark("8 digest");
        let (_, none, _) = r.cli(&["tasks"]);
        assert!(
            !none.contains("needs you") && !none.contains("working"),
            "step 9: nothing open:\n{none}"
        );
        self.captures.insert("theseus tasks, nothing open", none);
        r.mark("9 find");
    }

    /// h9tu1 3, never more. The board, the cards, the pointers and the forum post are created
    /// silent, and so is the fold of a turn's tool lines (build 325).
    /// Only a question, a failure and a flagged finish ring among the task paths' creates.
    /// The chat's own replies (the DM's turn, and what a task says in its post) ring by the owner's
    /// choice: counted apart, never judged; a ringing tool line is counted apart from those too.
    /// The spacing of the rings in one conversation is
    /// recorded, not judged: `ping_window_secs` (the 10 s rule) is off by default and the recipe
    /// leaves it off, and when on it can hold a question silent behind a chat reply
    /// (CLOUD_REPORT.md). Returns the rings' counts and the closest two in one conversation.
    /// What is created silent, and the tool lines that are not. Returns how many tool activity
    /// lines the journey made and how many of them rang, for the script's report.
    fn created_silent(&self, all: &[Msg], folds: &BTreeSet<String>) -> (usize, usize) {
        for m in all {
            let t = &m.versions[0];
            // The pointers, the notices and, since build 325, the folds of tool lines.
            if t.starts_with("📋 **Tasks**")
                || t.starts_with('🧵')
                || t.starts_with(SUBTEXT)
                || m.id == self.post().id.to_string()
            {
                assert!(m.silent(), "h9tu1 3: created silent: {t}");
            }
        }
        // The journey makes tool lines at all, and none of them rings: a fold never does (build 325, `docs/design/notify-channel.md`).
        let lines: Vec<(&str, bool, bool)> = all
            .iter()
            .map(|m| (m.versions[0].as_str(), folds.contains(&m.id), m.silent()))
            .collect();
        let (tools, rang) = tool_activity(&lines);
        assert!(
            tools > 0,
            "h9tu1 3: the journey made no tool activity line, so its silence is \
             untested; the bot's messages:\n{}",
            dump(all)
        );
        assert_eq!(
            rang,
            0,
            "h9tu1 3: a tool line rang; the bot's messages:\n{}",
            dump(all)
        );
        (tools, rang)
    }

    fn interrupts(&self) -> Value {
        let all = self.r.bot_messages();
        let folds = self.r.fold_ids();
        let (tool_lines, tools_rang) = self.created_silent(&all, &folds);
        let rings: Vec<&Msg> = all.iter().filter(|m| !m.silent()).collect();
        let count = |k: &str| {
            rings
                .iter()
                .filter(|m| kind(&m.versions[0], folds.contains(&m.id)) == k)
                .count()
        };
        let (questions, finishes, failures) =
            (count("question"), count("finish"), count("failure"));
        assert_eq!(failures, 0, "h9tu1 3: no task failed");
        // Both tasks ask within a few ms of each other. Where a question's card lands depends on
        // whether its task's place exists yet: in its own place it rings; in the DM, a place that
        // already pinged for a question still open, it is created silent, and a burst of questions
        // buzzes once (`courier/v2.rs`, theseus-2j2ka: a 30 s window, then a summary of how many need
        // you). Which of the two lands where is a race the fast hosts flip (theseus-r8fnh),
        // so the contract held here is: each question has a card, and a silent one has a ringing
        // card of a question in its channel inside the window before it.
        let cards: Vec<&Msg> = all
            .iter()
            .filter(|m| kind(&m.versions[0], folds.contains(&m.id)) == "question")
            .collect();
        assert_eq!(
            cards.len(),
            2,
            "h9tu1 3: a card for each question; the bot's messages:\n{}",
            dump(&all)
        );
        let window_ms = 30_000;
        let mut followers = 0;
        for c in cards.iter().filter(|m| m.silent()) {
            let leader = cards.iter().any(|l| {
                !l.silent()
                    && l.channel == c.channel
                    && l.created_ms <= c.created_ms
                    && c.created_ms - l.created_ms < window_ms
            });
            assert!(
                leader,
                "h9tu1 3: a question card created silent with no ring before it in its channel; \
                 the bot's messages:\n{}",
                dump(&all)
            );
            followers += 1;
        }
        assert!(
            questions >= 1 && questions + followers == 2,
            "h9tu1 3: a ring for a burst of questions; the bot's messages:\n{}",
            dump(&all)
        );
        assert_eq!(finishes, 2, "h9tu1 3: a ring for each finish");
        // A ringing tool line used to land in this list, because it had no kind of its own; it is
        // counted in `tool_lines_rang` instead, which says the same thing more exactly.
        let chat: Vec<String> = rings
            .iter()
            .filter(|m| kind(&m.versions[0], folds.contains(&m.id)) == "chat")
            .map(|m| {
                format!(
                    "{}: {}",
                    m.channel,
                    m.versions[0].chars().take(40).collect::<String>()
                )
            })
            .collect();
        let mut by_channel: std::collections::BTreeMap<&str, Vec<u64>> = Default::default();
        // The judged kinds, named rather than taken as "everything that is not chat": adding the
        // `"tool"` kind must not quietly pull tool lines into this spacing measurement, which is
        // about the interrupts a task path makes. The set here is what `!= "chat"` meant before.
        for m in rings.iter().filter(|m| {
            matches!(
                kind(&m.versions[0], folds.contains(&m.id)),
                "question" | "finish" | "failure"
            )
        }) {
            by_channel
                .entry(m.channel.as_str())
                .or_default()
                .push(m.created_ms);
        }
        let mut closest = u64::MAX;
        for at in by_channel.values_mut() {
            at.sort_unstable();
            closest = at.windows(2).map(|w| w[1] - w[0]).fold(closest, u64::min);
        }
        json!({"questions": questions, "burst_followers": followers, "finishes": finishes, "closest_ms": closest, "chat": chat, "tool_lines": tool_lines, "tool_lines_rang": tools_rang})
    }

    /// h9tu1 6, still fast: a plain turn stays within its frames while the run is on, and a change
    /// reaches a watching client in `p95_limit_ms` at p95 (10 ms in the real-time test, which the
    /// script runs; the gate's run only holds the change to not waiting on a poll).
    fn fast(&self, p95_limit_ms: u64) -> Value {
        let r = &self.r;
        let sid = r.s.call("session.open", json!({})).unwrap()["session_id"]
            .as_str()
            .unwrap()
            .to_string();
        let turn = |text: &str| {
            r.s.call(
                "turn.submit",
                json!({"session_id": sid, "input": text, "author": "test", "attachments": []}),
            )
            .unwrap()
        };
        // A first message with substance: the measured turn re-titles nothing, so it is a plain turn.
        turn("the first turn of this session");
        let plain = turn("a plain turn");
        let frames = plain["trace"]["attrs"]["frames"].as_u64().unwrap();
        assert!(frames <= 4, "h9tu1 6: a plain turn wrote {frames} frames");
        let delays = self.watcher.delays();
        assert!(delays.len() >= 20, "h9tu1 6: {} changes seen", delays.len());
        let p = p95(&delays);
        assert!(
            kept(&Busy::when_late(), Duration::from_millis(p), p95_limit_ms),
            "h9tu1 6: p95 {p} ms of {delays:?}"
        );
        json!({"frames": frames, "p95_ms": p, "changes": delays.len(), "max_ms": delays.last()})
    }
}

impl Journey {
    /// Steps 1 to 9 and the two measured checks, in order.
    fn run(p95_limit_ms: u64) -> (Self, Value, Value) {
        let mut j = Self::start();
        j.appear();
        j.ask();
        j.answer_and_join();
        j.pause_and_resume();
        j.end();
        j.digest_and_find();
        let interrupts = j.interrupts();
        let fast = j.fast(p95_limit_ms);
        eprintln!(
            "measured (ms): {:?}\ninterrupts: {interrupts}\nfast: {fast}",
            j.ms
        );
        (j, interrupts, fast)
    }

    /// `THESEUS_JOURNEY_REPORT` names a file to write each step's time and the measurements to, as
    /// JSON, for the script's report.
    fn report(&self, interrupts: &Value, fast: &Value) {
        let Ok(path) = std::env::var("THESEUS_JOURNEY_REPORT") else {
            return;
        };
        let steps: Vec<Value> = self
            .r
            .timeline
            .lock()
            .unwrap()
            .iter()
            .map(|(n, t)| json!({"step": n, "at_ms": t}))
            .collect();
        let report = json!({"steps": steps, "ms": self.ms, "interrupts": interrupts, "fast": fast,
            "captures": self.captures});
        std::fs::write(path, report.to_string()).unwrap();
    }
}

/// A tool activity line is allowed to ring; a pointer is not. The journey's "created silent" rule
/// (`interrupts`) used to read Discord's subtext prefix as "incidental, so it must not ring". Since
/// theseus-sju2s (S24-1) every tool line is subtext too, which made that rule demand silence from
/// lines that have always rung -- the red of 2026-11-13, predicted by name in the grey-tool-lines
/// review before it happened. The rule now exempts tool activity by kind, and this pins the line
/// that draws it, with the renderer's own shapes on one side and the real pointers and notices on
/// the other, so the exemption cannot be widened into "nothing in subtext ever rings" by accident.
/// Whether tool lines *should* ring is the owner's question, not this test's; what this test holds
/// is that the journey keeps asserting silence for what it was written to assert it for.
#[test]
fn a_tool_line_may_ring_and_a_pointer_may_not() {
    // `render::step::tool_lines`, one per state a call passes through, and the fold line.
    for t in [
        "-# ▫️ `fs.read` the north quay survey",
        "-# ⏳ `fs.read` the north quay survey",
        "-# ⏸️ `fs.write` the survey · waiting for approval",
        "-# ⏳ `shell` a long count · running in the background; the result will come back here",
        "-# ✅ `task.create` {…} · 🔔 notified (enforcement = notify) · 4 ms",
        "-# ❌ `fs.read` the gulls log · denied · 2 ms",
        "-# 🚫 `fs.write` the survey · not run",
        "-# ⏹️ `shell` a long count · stopped by ana",
        "-# 👍 `fs.write` the survey · approved by ana",
        "-# 👎 `fs.write` the survey · declined by ana",
        "-# ⏳ `shell` 🛡️ L1 · no network · a long count",
        "-# … 3 earlier call(s) · 🔔 2 notified",
        "-# … 1 earlier call(s)",
        "-# … 12 earlier call(s)",
    ] {
        assert_eq!(kind_of(t), "tool", "tool activity, free to ring: {t}");
    }
    // The pointers and the notices the clause was written for: subtext, and silent by construction
    // (`index_pointer` sends them with SUPPRESS_NOTIFICATIONS, `say_to` posts them `quiet`). The
    // first is the one this very journey makes, twice, where the DM's message reaches a task's post.
    for t in [
        "-# ↩ from the DM",
        "-# This task works in <#2>.",
        "-# This post starts nothing: its task works elsewhere, or is over.",
        "-# This channel is your tasks' board and reports; the conversation is in the DM.",
        "-# moved to <#2>",
        "-# ↻ Sent again after an outage: if the same message is just above, this is a copy.",
        "-# 2 turns · $0.01 of $5.00 · 1.2 s",
        "-# 💭 thought for 1 s",
        "-# `/cancel <task>` stops one.",
        "-# Edited in place as the tasks change.",
        // The last two are real production strings that open with the fold line's ellipsis and are
        // not tool activity: `horizon::clip_to` (`render/horizon.rs:374`) and the thinking fold's
        // tail (`render/process.rs:328`). Neither can lead a message in THIS journey today -- it
        // makes no agenda, and the fold tail always follows the `-# 💭 thinking` head -- so they are
        // pinned here rather than measured there. They are the reason the fold line is matched by
        // its shape and not by its `…`: were the bare ellipsis a mark again, both would be exempted
        // from the journey's silent rule and nothing would go red to say their silence had stopped
        // being asserted.
        "-# …cut; `theseus agenda` has the rest",
        "-# … (25 more characters)",
    ] {
        assert!(
            t.starts_with(SUBTEXT),
            "the clause only ever saw subtext: {t}"
        );
        assert_ne!(
            kind_of(t),
            "tool",
            "a pointer or a notice, which the journey still holds silent: {t}"
        );
    }
    // A turn's fold (issue 56): tool activity only when the binding's own record says the message
    // is a fold AND its text has the fold's head; either alone is not one.
    let folds = [
        "-# 3 steps: 2 reads, 1 search",
        "-# 1 step: 1 edit · 1 waiting for approval",
        "-# 💭 thought for 6 s · 1 step: 1 read",
        "-# 💭 thinking · 2 steps: 1 command, 1 other call · 1 in the background",
    ];
    for t in folds {
        assert_eq!(
            kind(t, true),
            "tool",
            "a fold, by its record and its head: {t}"
        );
        assert_ne!(kind(t, false), "tool", "the head alone is no fold: {t}");
    }
    for t in [
        "-# 3 stepsisters",
        "-# steps: 2 reads",
        "-# 💭 thought for 6 s",
        "-# moved to <#2>",
    ] {
        assert_ne!(kind(t, true), "tool", "a fold's record, not its head: {t}");
    }
    // An ordinary answer and a notice that begin with a fold's exact text: neither is tool
    // activity, and neither satisfies "one of them rang"; the real fold beside them does.
    let answer = "-# 1 step: 1 other call\nLow tide by the north chart is at 06:12.";
    let notice = "-# 1 step: 1 other call · this task works in <#2>.";
    for t in [answer, notice] {
        assert_ne!(kind(t, false), "tool", "no fold: {t}");
    }
    assert_eq!(
        tool_activity(&[(answer, false, false), (notice, false, false)]),
        (0, 0)
    );
    assert_eq!(
        tool_activity(&[
            (answer, false, false),
            (notice, false, false),
            ("-# 1 step: 1 other call", true, false),
        ]),
        (1, 1)
    );
}

/// The journey, step by step. Each step's assertions are named after it.
#[test]
fn the_owner_starts_asks_answers_joins_pauses_ends_and_finds_two_tasks() {
    let (j, interrupts, fast) = Journey::run(100);
    j.report(&interrupts, &fast);
}

/// The journey again, with the change latency held to 10 ms at p95: a measure of real time, which a
/// loaded machine does not meet (the same client reads each change on a starved thread).
#[test]
#[ignore = "real time: scripts/acceptance/journey.sh"]
fn a_change_reaches_a_watching_client_in_ten_ms_at_p95() {
    let (j, interrupts, fast) = Journey::run(10);
    j.report(&interrupts, &fast);
}

/// The gulls task asked, answered, ended: the smallest run that has an ended task.
fn finish_the_gulls(r: &Rig) {
    let (_, out, _) = r.cli(&["task", "start", GULLS]);
    let gulls = started_short(&out);
    within("the gulls question", 10_000, || {
        r.answer_id(&gulls).is_some()
    });
    let id = r.answer_id(&gulls).unwrap();
    r.cli_on_a_terminal(&["answer", &id, "2", "--no-wait"]);
    within("the gulls task ended", 20_000, || {
        r.task(GULLS).is_some_and(|t| t["state"] == "complete")
    });
}

/// Step 9: with nothing open, `theseus tasks` still points at the ended tasks, and `--ended` lists
/// and searches them (task-history).
#[test]
fn tasks_with_nothing_open_points_at_the_ended_tasks() {
    let r = Rig::new();
    finish_the_gulls(&r);
    let (_, none, _) = r.cli(&["tasks"]);
    assert!(none.contains("theseus tasks --ended"), "{none}");
    let (_, all, _) = r.cli(&["tasks", "--ended"]);
    assert!(all.contains(GULLS), "{all}");
    let (_, found, _) = r.cli(&["tasks", "--ended", "gulls"]);
    assert!(found.contains(GULLS), "{found}");
    let (_, missed, _) = r.cli(&["tasks", "--ended", "quay"]);
    assert!(!missed.contains(GULLS), "{missed}");
}

/// Step 8: the digest names each task with its report line (task-history).
#[test]
fn the_digest_names_each_task_with_its_report_line() {
    let r = Rig::new();
    finish_the_gulls(&r);
    let (_, digest, _) = r.cli(&["digest"]);
    assert!(
        digest
            .lines()
            .any(|l| l.contains(GULLS) && l.contains("Gulls counted: nine.")),
        "{digest}"
    );
}

/// Steps 2 and 3: the one progress line on the board row and in `theseus tasks`
/// (`$S of $L …`, contract C1; progress-words).
#[test]
fn the_progress_line_is_on_the_board_row_and_in_tasks() {
    let r = Rig::new();
    r.say(None, "Please start a quay task to survey the north quay.");
    let quay = r.short(QUAY);
    within("the quay question", 8000, || {
        r.question_card("Which pace").is_some()
    });
    // A row of a task that asks is its question (the board's Needs you, the CLI's `asks: …`);
    // once answered, the task works, and its rows carry the line.
    let qid = r.answer_id(&quay).unwrap();
    r.cli_on_a_terminal(&["answer", &qid, "2", "--no-wait"]);
    // The row, not its section's heading, carries the line (the join's wait looked for the cost
    // in the heading, which never has it).
    within("the line on the board's working row", 8000, || {
        r.board_row(&quay)
            .is_some_and(|(h, row)| !h.contains("Needs you") && row.contains(" of $25"))
    });
    let (_, tasks, _) = r.cli(&["tasks"]);
    let row = tasks.lines().find(|l| l.contains(&quay)).unwrap();
    assert!(row.contains(" of $25"), "{row}");
}

/// Step 6: `paused` first in the one line, on the board and the card (progress-words), and `theseus
/// task pause|resume` (task-history).
#[test]
fn a_paused_task_says_paused_first_and_the_cli_pauses_and_resumes_it() {
    let r = Rig::new();
    r.say(None, "Please start a quay task to survey the north quay.");
    let quay = r.short(QUAY);
    within("the quay question", 8000, || {
        r.question_card("Which pace").is_some()
    });
    let (code, out, err) = r.cli(&["task", "pause", &quay]);
    assert_eq!(code, 0, "{out}{err}");
    within("paused", 1000, || r.view(&quay)["paused"] == true);
    let post = r.post_made(&quay);
    // The cost is the spend of one turn against this rig's stand-in model: some cents, more or fewer with every word of
    // a tool, so only that it is there is held.
    let mut card = String::new();
    let busy = Busy::when_late();
    let t0 = Instant::now();
    while !(card.contains("paused") && card.contains("$0.0") && card.contains(" of $25")) {
        assert!(
            kept(&busy, t0.elapsed(), 4000),
            "no paused line on the card: {card}"
        );
        std::thread::sleep(Duration::from_millis(20));
        card = r.card(&post);
    }
    let (code, out, err) = r.cli(&["task", "resume", &quay]);
    assert_eq!(code, 0, "{out}{err}");
    within("running again", 1000, || r.view(&quay)["paused"] != true);
}

/// Step 7: the report carries a link to the task's post (discord-tasks).
#[test]
fn the_report_links_the_tasks_post() {
    let r = Rig::new();
    r.say(None, "Please start a quay task to survey the north quay.");
    let quay = r.short(QUAY);
    within("the quay question", 8000, || {
        r.question_card("Which pace").is_some()
    });
    let post = r.post_made(&quay);
    let qid = r.answer_id(&quay).unwrap();
    r.cli_on_a_terminal(&["answer", &qid, "2", "--no-wait"]);
    r.open_gate("join");
    within("the report", 30_000, || {
        r.latest(&format!("**{QUAY}** is done")).is_some()
    });
    let msg = r.latest(&format!("**{QUAY}** is done")).unwrap();
    assert!(
        msg.versions[0].contains(&format!("<#{}>", post.id)),
        "{}",
        msg.versions[0]
    );
}

/// A private tmux server for a real terminal: the chat's TUI draws only on a tty. Killed with it.
struct Tmux {
    name: String,
}

impl Tmux {
    /// None when there is no tmux to run a terminal in.
    fn start(cmd: &[&str], env: &[(&str, &str)]) -> Option<Self> {
        let name = format!(
            "jtui{}-{}",
            std::process::id(),
            UNIQ.fetch_add(1, Ordering::Relaxed)
        );
        let mut shell = String::from("env -u THESEUS_SESSION TERM=xterm-256color");
        for (k, v) in env {
            shell.push_str(&format!(" {k}={v}"));
        }
        for c in cmd {
            shell.push_str(&format!(" '{c}'"));
        }
        let ok = Command::new("tmux")
            .args([
                "-L",
                &name,
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-s",
                "chat",
            ])
            .args(["-x", "140", "-y", "40", &shell])
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(Self { name })
    }

    fn keys(&self, args: &[&str]) {
        let _ = Command::new("tmux")
            .args(["-L", &self.name, "send-keys", "-t", "chat"])
            .args(args)
            .status();
    }

    fn screen(&self) -> String {
        let out = Command::new("tmux")
            .args(["-L", &self.name, "capture-pane", "-p", "-t", "chat"])
            .output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }
}

impl Drop for Tmux {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.name, "kill-server"])
            .status();
    }
}

static UNIQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A task started with `/task new …` in the chat (chat-start-pause): typed into the real
/// `theseus chat` (the TUI) on a terminal of a private tmux server, against the rig's daemon. The
/// task exists under its title with a short id, and the chat says both. A host with no tmux or no
/// `theseus-tui` beside the CLI has no terminal to run it in, and says so.
#[test]
fn a_task_started_in_the_chat_has_a_short_id_and_a_title() {
    let bin = common::cli_bin();
    if !bin.with_file_name("theseus-tui").exists() {
        eprintln!("skipped: no theseus-tui beside {}", bin.display());
        return;
    }
    let r = Rig::new();
    let sock = r.s.path("sock");
    let state = r.s.path("xdg-state");
    let Some(tmux) = Tmux::start(
        &[
            &bin.to_string_lossy(),
            "--socket",
            &sock.to_string_lossy(),
            "chat",
        ],
        &[("XDG_STATE_HOME", &state.to_string_lossy())],
    ) else {
        eprintln!("skipped: no tmux to give the chat a terminal");
        return;
    };
    // The chat opens its conversation, then takes the command; ask again while it says it is not open.
    let mut sent = None::<Instant>;
    within("the task started from the chat", 30_000, || {
        if r.task("Count the terns").is_some() {
            return true;
        }
        let waited = sent.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
        if waited && !tmux.screen().contains("started Count the terns") {
            tmux.keys(&["C-u"]);
            tmux.keys(&["-l", "/task new Count the terns"]);
            tmux.keys(&["Enter"]);
            sent = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(250));
        false
    });
    let t = r.task("Count the terns").expect("the task exists");
    assert_eq!(t["title"], "Count the terns");
    let short = t["short"].as_str().unwrap().to_string();
    assert_eq!(short.chars().count(), 6, "a short id: {short}");
    within("the chat says what it started", 10_000, || {
        let screen = tmux.screen();
        screen.contains("started Count the terns") && screen.contains(&short)
    });
    let screen = tmux.screen();
    assert!(
        screen.contains(&format!("started Count the terns ({short})")),
        "{screen}"
    );
}

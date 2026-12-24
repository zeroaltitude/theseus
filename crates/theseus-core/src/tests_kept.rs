//! A capped result's whole output, kept and named (theseus-v73m): a job's
//! output past the result cap is kept, as it was printed, under the session's
//! outputs, the cut line names the file and the lines it left out, and
//! `fs_read` reads them without an approval; nothing else of the state dir
//! becomes readable; the sweep honours retirement, age and the total; and
//! `fs_read` of a long file returns a contiguous window, never a hole.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::json;
use theseus_protocol::SessionKind;
use theseus_tools::Tool;

use crate::node::{Body, ResultStatus};
use crate::outputs::Outputs;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::test_support::turn;
use crate::toolrun::order::At;
use crate::{Config, Core};

/// The value the job prints, which the scrubber knows: the record is raw, so
/// it is in the kept file and in the node as the job printed it (the exits
/// substitute it, the store does not).
const PLANTED: &str = "invented-secret-0f9a8b7c";

struct Rig {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    root: PathBuf,
    state: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig(script: Vec<Scripted>) -> Rig {
    rig_with(script, |_| {})
}

fn rig_with(script: Vec<Scripted>, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().canonicalize().unwrap();
    let root = state.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = 10;
    // The gate's stops are what the read of a kept output must not meet.
    cfg.policy.enforcement = Posture::Approve;
    cfg.policy.tools.insert("proc.run".into(), Posture::Open);
    tweak(&mut cfg);
    let store = Store::open(&state.join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let mut p = crate::rpc::Parts::for_tests(cfg, fake.clone(), store);
    p.scrubber = Arc::new(crate::scrub::Scrubber::with_values(vec![(
        PLANTED.into(),
        "demo_secret".into(),
    )]));
    let core = Core::build(p).unwrap();
    Rig {
        core,
        fake,
        root,
        state,
        _dir: dir,
    }
}

fn session(core: &Core) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    r.session_id
}

/// Each result: its tool, status, content, whether it was cut, and the file
/// it names.
/// The session's results in the order of their calls' ids: reads of one
/// response run together (theseus-d1hi), so the store holds them in the
/// order they finished, which a loaded machine changes.
fn results(core: &Core, sid: &str) -> Vec<(String, ResultStatus, String, bool, Option<String>)> {
    let mut all: Vec<_> = core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool_use_id,
                tool,
                status,
                content,
                truncated,
                full_ref,
                ..
            } => Some((tool_use_id, (tool, status, content, truncated, full_ref))),
            _ => None,
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter().map(|(_, r)| r).collect()
}

/// A command that prints 4,000 numbered lines with a failure in the
/// middle, and on line 10 the planted secret, from a file in the work dir
/// (the call's own input never holds it).
fn printer(root: &Path) -> serde_json::Value {
    std::fs::write(root.join("token.txt"), PLANTED).unwrap();
    json!({"argv": ["bash", "-c",
        "for i in $(seq 1 4000); do if [ $i = 2117 ]; then echo \"line $i: FAILED tide_pools::the_middle_case\"; \
         elif [ $i = 10 ]; then echo \"line $i: token $(cat token.txt)\"; else echo \"line $i: ok, a passing case of the roster\"; fi; done"
    ]})
}

/// The cut line's offset and file: `…lines A-B of the whole output, kept at
/// P; fs_read with offset=A …`.
fn cut(text: &str) -> (usize, String) {
    let at = text.find("of the whole output, kept at ").expect(text);
    let rest = &text[at + "of the whole output, kept at ".len()..];
    let path = rest[..rest.find("; fs_read").unwrap()].to_string();
    let off = &rest[rest.find("offset=").unwrap() + 7..];
    (off[..off.find(' ').unwrap()].parse().unwrap(), path)
}

#[tokio::test]
async fn a_capped_command_keeps_its_whole_raw_output_and_fs_read_reads_the_middle() {
    let r = rig(vec![Scripted::text("Ran it.")]);
    r.fake
        .script
        .lock()
        .unwrap()
        .push_front(Scripted::tools("", &[("t1", "proc_run", printer(&r.root))]));
    let sid = session(&r.core);
    assert_eq!(
        turn(&r.core, &sid, "run the roster").await.output,
        "Ran it."
    );
    let (tool, status, text, truncated, full_ref) = results(&r.core, &sid).remove(0);
    assert_eq!((tool.as_str(), status), ("proc.run", ResultStatus::Ok));
    assert!(truncated, "the cap cut it");
    assert!(
        !text.contains("FAILED"),
        "the failure is in the part not shown"
    );
    let (offset, path) = cut(&text);
    let kept = r.state.join("outputs").join(&sid).join("t1.out");
    assert_eq!(path, kept.display().to_string());
    assert_eq!(
        full_ref.as_deref(),
        Some(path.as_str()),
        "the node names it"
    );
    // The cut line names what the cap left out, counted in the whole output.
    let shown_last: usize = text[..text.find("…[").unwrap()]
        .lines()
        .last()
        .and_then(|l| l.strip_prefix("line "))
        .and_then(|l| l.split(':').next())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(offset, shown_last + 1, "{text}");
    assert!(
        text.contains(&format!("not shown: they are lines {offset}-")),
        "{text}"
    );
    // The whole output, as printed: the value the vault gave is in it.
    let whole = std::fs::read_to_string(&kept).unwrap();
    assert_eq!(whole.lines().count(), 4000);
    assert_eq!(
        whole.lines().nth(2116),
        Some("line 2117: FAILED tide_pools::the_middle_case")
    );
    assert_eq!(
        whole.lines().nth(9),
        Some(format!("line 10: token {PLANTED}").as_str())
    );
    // The node, read back out of the store, shows it too.
    assert!(
        text.contains(&format!("line 10: token {PLANTED}")),
        "the node is the record of what the job printed: {text}"
    );
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // fs_read at the cut line's offset reads the middle, with no approval.
    r.fake.script.lock().unwrap().extend([
        Scripted::tools(
            "",
            &[(
                "t2",
                "fs_read",
                json!({"path": path, "offset": 2110, "limit": 20}),
            )],
        ),
        Scripted::text("Found it."),
    ]);
    assert_eq!(
        turn(&r.core, &sid, "what failed?").await.output,
        "Found it."
    );
    let (tool, status, read, _, _) = results(&r.core, &sid).remove(1);
    assert_eq!(
        (tool.as_str(), status),
        ("fs.read", ResultStatus::Ok),
        "{read}"
    );
    assert!(
        read.contains("  2117\tline 2117: FAILED tide_pools::the_middle_case\n"),
        "{read}"
    );
    // The record is raw: the value is in the kept file and in the store's
    // frames (the WAL holds the node), and nothing masked it on the way.
    let held = |under: &Path| {
        files(under).into_iter().any(|f| {
            std::fs::read(&f)
                .unwrap()
                .windows(PLANTED.len())
                .any(|w| w == PLANTED.as_bytes())
        })
    };
    assert!(held(&state_outputs(&r)), "the kept file holds the value");
    assert!(
        held(&r.state.join("store")),
        "the store holds the node's value"
    );
    assert!(
        !whole.contains("[redacted:"),
        "nothing in the whole output was masked"
    );
}

/// The kept outputs' directory.
fn state_outputs(r: &Rig) -> PathBuf {
    r.state.join("outputs")
}

/// Every file under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// The gate's posture for an `fs_read` of `path` in `sid`, as the turn's
/// gate judges it.
fn posture(core: &Core, sid: &str, path: &Path) -> String {
    let tool = theseus_tools::fs::Read;
    let input = json!({"path": path});
    let plan = tool.plan(&input, &core.tools.ctx).unwrap();
    let at = At {
        place: core.runner.view_of(sid),
        labels: &|| None,
        mcp: &|| None,
        glide: None,
        session: Some(sid),
        ctx: &core.tools.ctx,
        routine: None,
    };
    let (d, _) = core
        .tools
        .judge(&at, &tool, &plan, &input, &mut |_, _| {})
        .unwrap();
    d.posture.as_str().into()
}

/// A session's own kept outputs are readable, and since 1.0.4 so is every
/// other session's: what kept one session out of another's outputs was the
/// approve list's hold on the outputs dir (a deployment listed the state
/// dir's children in its own `approve_paths`), and the owner retired the
/// approve list on 2026-11-03 (theseus-c4i8m). The roots never did it — they
/// only label a read outside them (theseus-m9fdg) — and the floor is the
/// store, the spool and the bindings, not the outputs. So with the template's
/// `"fs.read" = "open"` a read of another session's output is now open.
/// Nothing was added to the floor to replace it, by the row's scope; this
/// test pins the new truth so the change is read and not discovered.
#[tokio::test]
async fn a_sessions_kept_outputs_are_readable_and_so_are_another_sessions() {
    let r = rig_with(vec![], |_| {});
    let (mine, other) = (session(&r.core), session(&r.core));
    let out = r.state.join("outputs");
    assert_eq!(
        posture(&r.core, &mine, &out.join(&mine).join("t1.out")),
        "open"
    );
    // Another session's, the outputs folder itself, and a climb out of the
    // session's folder: each used to wait, and each is now the posture's,
    // which the template sets open for `fs.read` and the outside-the-roots
    // label raises to a notice. A notice is not a hold: the read runs.
    for p in [
        out.join(&other).join("t1.out"),
        out.join("t1.out"),
        out.join(&mine).join("..").join(&other).join("t1.out"),
    ] {
        assert_eq!(posture(&r.core, &mine, &p), "notify", "{}", p.display());
    }
    // A read of the store is Theseus's own text since issue 146: the posture's, raised to a notice,
    // never silent; a write of it is still the floor's.
    assert_eq!(
        posture(&r.core, &mine, &r.state.join("store").join("index.redb")),
        "notify"
    );
    // Inside the roots, as before.
    assert_eq!(posture(&r.core, &mine, &r.root.join("a.rs")), "open");
}

/// A file of `n` numbered lines of about 100 characters.
fn source(root: &Path, name: &str, n: usize) {
    let text: String = (1..=n)
        .map(|i| format!("// line {i:05} of the tide tables {}\n", "~".repeat(64)))
        .collect();
    std::fs::write(root.join(name), text).unwrap();
}

#[tokio::test]
async fn fs_read_of_a_long_file_is_a_contiguous_window_and_other_tools_keep_both_ends() {
    let r = rig(vec![
        Scripted::tools(
            "",
            &[
                ("t1", "fs_read", json!({"path": "mid.rs"})),
                ("t2", "fs_read", json!({"path": "big.rs"})),
                (
                    "t3",
                    "fs_grep",
                    json!({"pattern": "tide", "path": "big.rs", "max_results": 500}),
                ),
            ],
        ),
        Scripted::text("Read."),
    ]);
    source(&r.root, "mid.rs", 600);
    source(&r.root, "big.rs", 3_000);
    let sid = session(&r.core);
    assert_eq!(turn(&r.core, &sid, "read them").await.output, "Read.");
    let got = results(&r.core, &sid);
    let numbers = |t: &str| -> Vec<usize> {
        t.lines()
            .filter_map(|l| l.split_once('\t'))
            .filter_map(|(n, _)| n.trim().parse().ok())
            .collect()
    };
    // 60 KB: whole.
    let (_, _, mid, cut, _) = &got[0];
    assert_eq!(numbers(mid), (1..=600).collect::<Vec<_>>());
    assert!(!cut && mid.chars().count() > 60_000);
    // 300 KB: a window from line 1, contiguous, with its footer.
    let (_, _, big, cut, _) = &got[1];
    let shown = numbers(big);
    let last = *shown.last().unwrap();
    assert_eq!(shown, (1..=last).collect::<Vec<_>>(), "no hole");
    assert!(!cut && big.chars().count() <= 100_000 && last > 900);
    assert!(
        big.ends_with(&format!(
            "[showing lines 1-{last} of 3000; pass offset={} to read on]\n",
            last + 1
        )),
        "{}",
        &big[big.len() - 300..]
    );
    // Another tool keeps head and tail at 30,000, and keeps no file.
    let (tool, _, grep, cut, full_ref) = &got[2];
    assert_eq!(tool, "fs.grep");
    assert!(
        *cut && full_ref.is_none(),
        "{} {cut} {full_ref:?}: {}",
        grep.chars().count(),
        &grep[grep.len().saturating_sub(300)..]
    );
    assert!(grep.chars().count() <= 30_200, "{}", grep.chars().count());
    assert!(
        grep.contains("line 00001 ") && grep.contains("line 00500 "),
        "both ends"
    );
    assert!(grep.contains(" not shown"));
}

/// Set a file's time of last write.
fn aged(p: &Path, at: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(p)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

#[test]
fn the_sweep_honours_retirement_age_and_the_total() {
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::now();
    let day = Duration::from_secs(24 * 60 * 60);
    // A week's keep and 100 bytes in all.
    let o = Outputs::new(dir.path().to_path_buf(), 7, 100);
    let put = |s: &str, c: &str, len: usize, age: Duration| {
        let p = o.path_for(s, c).unwrap();
        o.keep_text(&"x".repeat(len), &p).unwrap();
        aged(&p, now - age);
        p
    };
    let retired = put("ses_retired", "c1", 10, Duration::ZERO);
    let old = put("ses_live", "c1", 10, day * 8);
    let oldest = put("ses_live", "c2", 40, day * 3);
    let middle = put("ses_live", "c3", 40, day * 2);
    let newest = put("ses_other", "c1", 40, day);
    let s = o.sweep(&|sid| sid == "ses_retired", now);
    assert!(!retired.exists(), "its session retired");
    assert!(
        !retired.parent().unwrap().exists(),
        "its empty folder went too"
    );
    assert!(!old.exists(), "past the keep");
    assert!(!oldest.exists(), "the oldest went first, past the total");
    assert!(middle.exists() && newest.exists());
    assert_eq!(
        (s.removed, s.removed_bytes, s.kept, s.kept_bytes),
        (3, 60, 2, 80)
    );
}

#[tokio::test]
async fn the_cores_sweep_reads_a_retired_session_from_the_store() {
    let r = rig(vec![]);
    let (live, gone) = (session(&r.core), session(&r.core));
    let o = &r.core.tools.outputs;
    let (a, b) = (
        o.path_for(&live, "t1").unwrap(),
        o.path_for(&gone, "t1").unwrap(),
    );
    o.keep_text("kept", &a).unwrap();
    o.keep_text("kept", &b).unwrap();
    let mut rec: SessionRecord = r.core.store.get_session(&gone).unwrap().unwrap();
    rec.turns = 1;
    rec.retired = Some(theseus_protocol::SessionRetired {
        reason: theseus_protocol::RetiredReason::ByHand,
        at_ms: theseus_protocol::now_unix_ms(),
    });
    r.core.store.put_session(&gone, &rec).unwrap();
    let mut rec: SessionRecord = r.core.store.get_session(&live).unwrap().unwrap();
    rec.turns = 1;
    r.core.store.put_session(&live, &rec).unwrap();
    let s = r.core.sweep_outputs();
    assert!(a.exists() && !b.exists(), "{s:?}");
}

/// The config's two keys, with their defaults.
#[test]
fn the_outputs_keys_default_to_a_week_and_two_gib() {
    let t = crate::config::ToolsConfig::default();
    assert_eq!((t.outputs_keep_days, t.outputs_max_bytes), (7, 2 << 30));
    let cfg: crate::config::ToolsConfig =
        toml::from_str("outputs_keep_days = 2\noutputs_max_bytes = 1024\n").unwrap();
    assert_eq!((cfg.outputs_keep_days, cfg.outputs_max_bytes), (2, 1024));
}

/// A result too short to be cut is the record of what the tool printed: its
/// node holds the value as written, and carries no `redactions` count (the
/// meta field is optional and nothing writes it now).
#[tokio::test]
async fn a_result_node_holds_the_value_as_printed_and_counts_no_redactions() {
    let r = rig(vec![Scripted::text("Read it.")]);
    std::fs::write(r.root.join("token.txt"), PLANTED).unwrap();
    r.fake.script.lock().unwrap().push_front(Scripted::tools(
        "",
        &[("t1", "proc_run", json!({"argv": ["cat", "token.txt"]}))],
    ));
    let sid = session(&r.core);
    turn(&r.core, &sid, "read the token file").await;
    let (_, _, text, truncated, _) = results(&r.core, &sid).remove(0);
    assert!(!truncated);
    assert!(text.contains(PLANTED), "{text}");
    assert!(!text.contains("[redacted:"), "{text}");
    let meta = r
        .core
        .store
        .session_nodes(&sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            Body::ToolResult { meta, .. } => Some(meta),
            _ => None,
        })
        .unwrap();
    assert!(meta.get("redactions").is_none(), "{meta}");
}

/// The ledger's narrative line for a job names it as it was asked for: the
/// gate's `why` and the started line's subject are not scrubbed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_narrative_names_a_job_as_it_was_asked_for() {
    let r = rig_with(vec![Scripted::text("Printed.")], |_| {});
    r.fake.script.lock().unwrap().push_front(Scripted::tools(
        "",
        &[("t1", "proc_run", json!({"argv": ["echo", PLANTED]}))],
    ));
    let sid = session(&r.core);
    turn(&r.core, &sid, "print it").await;
    let lines = r.core.narrator.tail();
    assert!(
        lines.iter().any(|l| l.text.contains(PLANTED)),
        "the line says what ran: {lines:#?}"
    );
    assert!(
        lines.iter().all(|l| !l.text.contains("[redacted:")),
        "{lines:#?}"
    );
}

/// A task report's kept whole copy is the report as it was written.
#[tokio::test]
async fn a_task_reports_kept_copy_is_the_report_as_written() {
    let r = rig(vec![]);
    let sid = session(&r.core);
    let report = crate::task::Report {
        more_usd: None,
        task: "tsk_x".into(),
        short: "x1".into(),
        execution_id: "exe_x".into(),
        title: None,
        outcome: "complete",
        node: None,
        text: Some(format!("found the key {PLANTED}\n{}", "more\n".repeat(400))),
        reason: None,
        spent_micros: 0,
        limit_micros: 0,
        turns: 1,
        elapsed_ms: 1,
        target: None,
        check: None,
        ran_on: None,
        joined: 0,
        unread: Vec::new(),
    };
    let (_, cut, kept) =
        crate::task_wait::fit(&r.core, &sid, &report, 200, &crate::scrub::Cuts::none());
    assert!(cut);
    let whole = std::fs::read_to_string(kept.expect("kept")).unwrap();
    assert!(
        whole.contains(&format!("found the key {PLANTED}")),
        "{whole}"
    );
}

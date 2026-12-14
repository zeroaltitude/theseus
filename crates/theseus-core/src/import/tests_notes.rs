//! The agent-notes import's say, through the whole core (issue 127; it was the `[import.notes]` switch): with no say
//! every note is refused and its refusal carries the durable-versus-run-state rule's reading, which is what makes it
//! the preview; with the owner's say a durable note is written and a run-state one still refused unless he asked for
//! those too; and the say from an agent's process is refused, with nothing written. The notes are invented and hold
//! no person's name and no real path.
//!
//! The rule itself is tested pure in `notes/tests.rs`; this file tests the GATE: that the say reaches the write, that
//! no client goes round it, and that a refusal is not a store write.

use serde_json::{json, Value};

use theseus_protocol::import::{
    ImportEpisodesParams, ImportEpisodesResult, ImportLine, NotesWrite,
};
use theseus_protocol::{error_code, method};

use super::tests::{call_as, import, lines};
use super::{episode, notes, session_id_of};
use crate::approval::{Client, Surface};
use crate::config::MemoryMode;
use crate::peer_proc::{Behind, JOB};
use crate::session::SessionRecord;
use crate::tests_recall::{rig_with, Rig};

/// The import tests' own rig: nothing about notes is a setting any more.
fn rig_of_notes() -> Rig {
    rig_with(MemoryMode::Live, |_| {})
}

/// The owner's terminal.
fn owners() -> Client {
    Client::new("cli", Surface::Cli)
}

/// One batch sent by `who`, with `say` (`theseus import notes --write` sends it): its result, or its error.
async fn import_say(
    core: &std::sync::Arc<crate::Core>,
    lines: Vec<ImportLine>,
    say: Option<NotesWrite>,
    who: Client,
) -> Result<ImportEpisodesResult, (i64, String)> {
    let p = serde_json::to_value(ImportEpisodesParams {
        file: "notes.jsonl".into(),
        lines,
        notes: say,
        ..Default::default()
    })
    .unwrap();
    call_as(core, who, method::IMPORT_EPISODES, p)
        .await
        .map(|v| serde_json::from_value(v).unwrap())
}

/// The owner's say from his own terminal.
async fn written(
    core: &std::sync::Arc<crate::Core>,
    lines: Vec<ImportLine>,
    keep_run_state: bool,
) -> ImportEpisodesResult {
    import_say(core, lines, Some(NotesWrite { keep_run_state }), owners())
        .await
        .unwrap()
}

const TAG: &str = "agent-notes-2026-11";

/// A rules note: source (1) and (4)'s shape.
const RULES: &str = "\
- The gate runs before every commit, and you chain the commit with `&&`.
- Every commit subject is `area: what changed (<issue id>)`, in lower case.
- A lane never writes a shared file: those change only at the join.
";

/// A run log: most of source (2)'s shape.
const LOG: &str = "Ran the suite after the rebase. Pushed it. Waiting for the reviewer now.\n";

/// One note as the exporter writes it: one message holding the whole note,
/// its place `file` and the place's name the note's path.
fn note(name: &str, text: &str, n: u64) -> Value {
    let mut v = json!({
        "format": 1,
        "import_tag": TAG,
        "episode_id": format!("ep_{:064x}", 0x9f31_0000u64 + n),
        "source": episode::NOTES_SOURCE,
        "agent": "wren",
        "place": {"kind": "file", "name": name},
        "as_of": {"start": "2026-11-09T08:00:00Z", "end": "2026-11-09T08:00:00Z"},
        "labels": {"sensitivity": "company-confidential", "topic": ["theseus/building"]},
        "summary": null,
        "messages": [{
            "idx": 0, "time": "2026-11-09T08:00:00Z", "author": "wren",
            "integrity": "operator", "text": text,
            "unit": format!("note-{n}"), "sha256": "cd".repeat(32),
        }],
    });
    v["hash"] = json!(episode::hash_of(&v));
    v
}

/// The two notes every test sends: a rules note and a run log.
fn both() -> Vec<Value> {
    vec![
        note("refs/building.md", RULES, 1),
        note("notes/day.md", LOG, 2),
    ]
}

/// Whether the note's imported session is in the store.
fn stored(core: &std::sync::Arc<crate::Core>, e: &Value) -> bool {
    let sid = session_id_of(e["episode_id"].as_str().unwrap());
    core.store
        .get_session::<SessionRecord>(&sid)
        .unwrap()
        .is_some()
}

/// No say. Both notes are refused, nothing is written, and each refusal names the rule, its document and what it
/// read the note as: the preview the owner is shown.
#[tokio::test]
async fn with_no_say_every_note_is_refused_with_its_reading_and_nothing_is_written() {
    let r = rig_of_notes();
    let c = &r.core;
    let eps = both();
    let before = c.store.stats().unwrap().frames_appended;
    let got = import(c, lines(&eps)).await;
    assert_eq!((got.read, got.imported, got.nodes), (2, 0, 0), "{got:?}");
    assert_eq!(got.rejected.len(), 2, "{:?}", got.rejected);
    assert_eq!(
        c.store.stats().unwrap().frames_appended - before,
        0,
        "a refusal writes no frame"
    );
    for x in &got.rejected {
        assert!(
            x.why.contains("a preview: no agent note is written"),
            "{x:?}"
        );
        assert!(x.why.contains(notes::RULE_DOC), "it names the rule: {x:?}");
    }
    // The dry run's point: the reading, note by note, with nothing written.
    assert!(
        got.rejected[0].why.contains("durable (3 rule lines)"),
        "{:?}",
        got.rejected[0]
    );
    assert!(
        got.rejected[1]
            .why
            .contains("run state (it states no rule)"),
        "{:?}",
        got.rejected[1]
    );
    for e in &eps {
        assert!(!stored(c, e), "nothing was written for {}", e["place"]);
    }
}

/// The owner's say, run state not asked for: the durable note is written and the run log is refused and named.
#[tokio::test]
async fn with_the_owners_say_the_durable_note_is_written_and_the_run_log_is_refused() {
    let r = rig_of_notes();
    let c = &r.core;
    let eps = both();
    let got = written(c, lines(&eps), false).await;
    assert_eq!((got.read, got.imported, got.nodes), (2, 1, 1), "{got:?}");
    assert_eq!(got.rejected.len(), 1, "{:?}", got.rejected);
    let why = &got.rejected[0].why;
    assert!(why.contains("run-state notes were not asked for"), "{why}");
    assert!(why.contains("run state"), "{why}");
    assert!(stored(c, &eps[0]), "the rules note went in");
    assert!(!stored(c, &eps[1]), "the run log did not");
}

/// The say with run state asked for: the run-state half goes in as well, which is the only say under which it does.
#[tokio::test]
async fn with_run_state_asked_for_the_run_log_goes_in_too() {
    let r = rig_of_notes();
    let c = &r.core;
    let eps = both();
    let got = written(c, lines(&eps), true).await;
    assert_eq!((got.read, got.imported, got.nodes), (2, 2, 2), "{got:?}");
    assert!(got.rejected.is_empty(), "{:?}", got.rejected);
    assert!(stored(c, &eps[0]) && stored(c, &eps[1]));
}

/// The gate is the NOTES source's alone: it holds up no other import. The positive count is asserted beside the
/// zero, so an empty batch cannot pass this.
#[tokio::test]
async fn no_say_holds_back_no_other_source() {
    let r = rig_of_notes();
    let c = &r.core;
    let mut other = note("refs/building.md", RULES, 7);
    other["source"] = json!(episode::SYNC_SOURCE);
    other["place"] = json!({"kind": "dm", "name": "quay"});
    other["hash"] = json!(episode::hash_of(&other));
    let eps = vec![other, note("notes/day.md", LOG, 8)];
    let got = import(c, lines(&eps)).await;
    assert_eq!((got.read, got.imported), (2, 1), "{got:?}");
    assert_eq!(got.rejected.len(), 1, "{:?}", got.rejected);
    assert!(stored(c, &eps[0]), "the sync's episode went in");
    assert!(!stored(c, &eps[1]), "the agent note did not");
}

// --------------------------------- the exporters' own lines, end to end ---

/// The repository's root, from this crate's manifest directory.
fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

/// Run one of the exporters and give its stdout, or `None` where there is no
/// `python3` to run it (said loudly, never silently skipped).
fn exporter(script: &str, args: &[&str]) -> Option<String> {
    let root = repo_root();
    let out = std::process::Command::new("python3")
        .arg(root.join("scripts").join(script))
        .args(args)
        .current_dir(&root)
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            eprintln!("tests_notes: no python3 to run {script} ({e}): this check did not run");
            return None;
        }
    };
    assert!(
        out.status.success(),
        "{script} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8(out.stdout).expect("utf-8"))
}

/// What `scripts/notes-export.py` writes is what the daemon takes: the lines
/// parse, the gate classifies them, and with the owner's say the rules note
/// goes in. This is the cross-language contract — the exporter's canonical
/// JSON and the format's hash check — and nothing else holds it.
#[tokio::test]
async fn the_notes_exporters_lines_are_what_the_daemon_takes() {
    let dir = tempfile::tempdir().unwrap();
    let refs = dir.path().join("refs");
    std::fs::create_dir_all(&refs).unwrap();
    std::fs::write(refs.join("building.md"), RULES).unwrap();
    std::fs::write(dir.path().join("day-notes.md"), LOG).unwrap();
    let Some(out) = exporter(
        "notes-export.py",
        &[
            "--root",
            dir.path().to_str().unwrap(),
            "--tag",
            TAG,
            "--agent",
            "wren",
        ],
    ) else {
        return;
    };
    let lines: Vec<theseus_protocol::import::ImportLine> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| theseus_protocol::import::ImportLine {
            line: i as u64 + 1,
            text: l.to_string(),
        })
        .collect();
    assert_eq!(lines.len(), 2, "two notes: {out}");
    // With the owner's say, the rules note is written and the log is refused by the rule: so the exporter's
    // episodes are valid AND the rule reaches them.
    let r = rig_of_notes();
    let got = written(&r.core, lines, false).await;
    assert_eq!((got.read, got.imported), (2, 1), "{got:?}");
    assert_eq!(got.rejected.len(), 1, "{:?}", got.rejected);
    assert!(
        got.rejected[0].why.contains("run state"),
        "{:?}",
        got.rejected[0]
    );
}

/// What `scripts/rows-export.py` writes is what the daemon takes, and a row
/// is NOT gated by the notes' say: with no say a Beads row goes
/// in, because a row is durable until it is retired (the owner, 2026-11-12).
#[tokio::test]
async fn the_rows_exporters_lines_are_taken_with_no_notes_say() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.json");
    std::fs::write(
        &path,
        r#"[{"id":"theseus-da9hv","title":"Theseus holds its operating notes","status":"open",
             "labels":["memory"],"description":"Everything an agent needs.",
             "updated":"2026-11-12T20:58:24Z"},
            {"id":"theseus-shut","title":"A finished thing","status":"closed"}]"#,
    )
    .unwrap();
    let Some(out) = exporter(
        "rows-export.py",
        &["--beads", path.to_str().unwrap(), "--tag", "rows-2026-11"],
    ) else {
        return;
    };
    let lines: Vec<theseus_protocol::import::ImportLine> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| theseus_protocol::import::ImportLine {
            line: i as u64 + 1,
            text: l.to_string(),
        })
        .collect();
    assert_eq!(lines.len(), 1, "the retired row is left out: {out}");
    let r = rig_of_notes();
    let got = import(&r.core, lines).await;
    assert_eq!((got.read, got.imported, got.nodes), (1, 1, 1), "{got:?}");
    assert!(got.rejected.is_empty(), "{:?}", got.rejected);
}

/// The say counts only from the owner in person (issue 127): from an agent's process, or a Theseus job's, the batch
/// is refused whole, the refusal is recorded, and nothing is written; the same batch from his terminal writes.
#[tokio::test]
async fn the_say_from_an_agents_process_writes_nothing() {
    let r = rig_of_notes();
    let c = &r.core;
    let eps = both();
    for who in [Behind::Agent("claude".into()), Behind::Agent(JOB.into())] {
        let client = owners().behind(who.clone());
        let say = Some(NotesWrite {
            keep_run_state: true,
        });
        let (code, msg) = import_say(c, lines(&eps), say, client).await.unwrap_err();
        assert_eq!(code, error_code::REFUSED, "{who:?}: {msg}");
        assert!(
            msg.contains("an agent's process") && msg.contains("Nothing was written"),
            "{msg}"
        );
        for e in &eps {
            assert!(!stored(c, e), "{who:?} wrote nothing for {}", e["place"]);
        }
    }
    // The refusals are on the record, one row each, naming the import.
    let refused: Vec<_> = crate::tests_judge::kinds(&c.store, "approval.refused")
        .into_iter()
        .filter(|row| row.data["act"] == method::IMPORT_EPISODES)
        .collect();
    assert_eq!(refused.len(), 2, "each refusal recorded: {refused:?}");
    // And from his own terminal the same say writes.
    let got = written(c, lines(&eps), true).await;
    assert_eq!(got.imported, 2, "{got:?}");
}

/// The daemon's own walk (`notes_dir`, the import_notes tool's) writes the very episodes `scripts/notes-export.py`
/// writes (the terminal's `theseus import notes`): the same ids, the same hashes, the same fields, and the same
/// notes left out. So the card and the terminal's preview read one directory the same way.
#[test]
fn the_daemons_walk_writes_the_exporters_episodes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("refs/deep")).unwrap();
    std::fs::create_dir_all(dir.path().join(".hidden")).unwrap();
    std::fs::write(dir.path().join("refs/building.md"), RULES).unwrap();
    std::fs::write(
        dir.path().join("refs/deep/more.txt"),
        "Some text, ünïcode.\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("day-notes.md"), LOG).unwrap();
    std::fs::write(dir.path().join(".hidden/x.md"), "x\n").unwrap();
    std::fs::write(dir.path().join("api_key.md"), "x\n").unwrap();
    std::fs::write(dir.path().join("empty.md"), "\n").unwrap();
    std::fs::write(dir.path().join("run.sh"), "echo\n").unwrap();
    // A link reads nothing on either side.
    std::os::unix::fs::symlink(
        dir.path().join("day-notes.md"),
        dir.path().join("linked.md"),
    )
    .unwrap();
    let Some(out) = exporter(
        "notes-export.py",
        &["--root", dir.path().to_str().unwrap(), "--tag", TAG],
    ) else {
        return;
    };
    let mut theirs: Vec<Value> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    theirs.sort_by(|a, b| {
        a["place"]["name"]
            .as_str()
            .cmp(&b["place"]["name"].as_str())
    });
    let w = super::notes_dir::walk(dir.path()).unwrap();
    let ours: Vec<Value> = w
        .notes
        .iter()
        .map(|n| super::notes_dir::episode(n, TAG))
        .collect();
    assert_eq!(ours.len(), 3, "{ours:?}");
    assert_eq!(ours, theirs);
    assert_eq!((w.empty, w.secret_name), (1, 1));
}

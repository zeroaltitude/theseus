//! The agents' notes at the nightly sync (`notes_sync`, build 308), through the whole core: off by default; new, changed,
//! gone and erased notes; no doubles with an earlier import; the label; what is never read; a run cut between two frames;
//! and what the run says. The agents and their notes are invented.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::import_sync::{ImportSyncRecord, ImportSyncResult};
use theseus_protocol::method;

use super::notes_sync::{self, tag_of, AgentRun, At, Folder, LastRun};
use super::sync::SyncState;
use super::sync_run::{finished_with, Ran};
use super::tests::{call_as, import, lines};
use super::{episode, node_id_of, session_id_of, write, ImportedFrom};
use crate::approval::{Client, Surface};
use crate::config::import::NotesFolder;
use crate::config::MemoryMode;
use crate::node::Body;
use crate::scrub::Cuts;
use crate::tests_recall::{rig_with, Rig};
use crate::Core;

/// A rig whose settings name `folders`: agent, folder, label.
fn rig(folders: &[(&str, &Path, &str)]) -> Rig {
    let named: Vec<(String, NotesFolder)> = (folders.iter())
        .map(|(agent, dir, label)| {
            let f = NotesFolder {
                notes_dir: dir.display().to_string(),
                sensitivity: label.to_string(),
                also: Vec::new(),
            };
            (agent.to_string(), f)
        })
        .collect();
    rig_with(MemoryMode::Live, move |c| {
        c.import.notes.folders = named.into_iter().collect();
    })
}

/// An agent's folder holding `files`, each with its folders made.
fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    files.iter().for_each(|(rel, text)| put(&d, rel, text));
    d
}

fn put(d: &tempfile::TempDir, rel: &str, text: &str) {
    let p = d.path().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn run(c: &Arc<Core>) -> LastRun {
    c.notes_sync("the test", || false).await.unwrap()
}

/// Every session under `agent`'s tag: its provenance and its text, none when erased; by path, then erased ones first.
fn held(c: &Core, agent: &str) -> Vec<(ImportedFrom, Option<String>)> {
    let all = write::sessions_of_tag(&c.store, &tag_of(agent), &|| false);
    let mut out: Vec<_> = (all.unwrap().unwrap().into_values())
        .map(|r| {
            let node = c.store.get_node(&node_id_of(&r.session_id, 0)).unwrap();
            let text = match node.unwrap().1.body {
                Body::Imported { text, .. } => Some(text),
                _ => None,
            };
            (*r.imported.unwrap(), text)
        })
        .collect();
    out.sort_by_key(|(i, t)| (i.place.name.clone(), t.is_some()));
    out
}

/// The texts held of `agent`'s notes, by path: the erased ones left out.
fn texts(c: &Core, agent: &str) -> Vec<(String, String)> {
    (held(c, agent).into_iter())
        .filter_map(|(i, t)| Some((i.place.name?, t?)))
        .collect()
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    (of.iter())
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// The record a night's `theseus import sync` ends with, sent from the owner's terminal.
async fn record(c: &Arc<Core>, rec: &ImportSyncRecord) -> ImportSyncResult {
    let p = serde_json::to_value(rec).unwrap();
    let who = Client::new("cli", Surface::Cli);
    let v = call_as(c, who, method::IMPORT_SYNC_RECORD, p).await;
    serde_json::from_value(v.unwrap()).unwrap()
}

/// No folder named, nothing is read, written or said.
#[tokio::test]
async fn it_is_off_until_a_folder_is_named() {
    let r = rig(&[]);
    assert!(r.core.notes_sync("the test", || false).await.is_none());
    let got = record(&r.core, &ImportSyncRecord::default()).await;
    assert_eq!((got.sync.notes, got.sync.warn), (None, None));
    assert_eq!(r.core.health().imported.sync.unwrap().notes, None);
}

/// The first run brings in `MEMORY.md` and `memory/*.md`, each with its agent, its label and its path, and nothing else of
/// the folder; a second writes nothing.
#[tokio::test]
async fn new_notes_come_in_once_with_their_agent_and_their_label() {
    let wren = folder(&[
        ("MEMORY.md", "The tide table is on the north wall.\n"),
        ("memory/2026-12-01.md", "Mended the net.\n"),
        ("memory/deep/2026-12-01.md", "Below the folder.\n"),
        ("memory/.draft.md", "Hidden.\n"),
        ("memory/list.txt", "No note.\n"),
        ("SOUL.md", "Not a note.\n"),
    ]);
    let r = rig(&[("wren", wren.path(), "personal")]);
    let c = &r.core;
    let first = run(c).await;
    let want = AgentRun {
        new: 2,
        ..AgentRun::default()
    };
    assert_eq!(first.agents["wren"], want);
    let got = held(c, "wren");
    assert_eq!(
        texts(c, "wren"),
        pairs(&[
            ("MEMORY.md", "The tide table is on the north wall.\n"),
            ("memory/2026-12-01.md", "Mended the net.\n"),
        ])
    );
    for (i, _) in &got {
        assert_eq!(i.agent.as_deref(), Some("wren"));
        assert_eq!(i.labels.sensitivity, "personal");
        assert_eq!(i.source, episode::NOTES_SOURCE);
        // Every imported session's place is private, whatever its episode says.
        let place = c.runner.place_of(&session_id_of(&i.episode_id));
        assert!(matches!(place, theseus_memory::recall::Place::Private));
    }
    let before = c.store.last_position();
    let again = run(c).await;
    assert_eq!(
        (again.agents["wren"].new, again.agents["wren"].same),
        (0, 2)
    );
    // One record since: the run's own, for health.
    assert_eq!(c.store.last_position(), before + 1);
    let tag = &write::list(&c.store).unwrap().tags[0];
    assert_eq!((tag.sessions, tag.erased), (2, 0));
}

/// A changed note's new text stands alone: the older one is a tombstone, in the same frame. A note that goes back to an
/// older text comes in again, and the tag's counts follow.
#[tokio::test]
async fn a_changed_note_takes_the_place_of_its_older_text() {
    let wren = folder(&[("memory/a.md", "One.\n"), ("memory/b.md", "Still.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    run(c).await;
    for text in ["One. Two.\n", "One.\n"] {
        put(&wren, "memory/a.md", text);
        let got = run(c).await;
        assert_eq!(
            (got.agents["wren"].changed, got.agents["wren"].same),
            (1, 1)
        );
        assert_eq!(
            texts(c, "wren"),
            pairs(&[("memory/a.md", text), ("memory/b.md", "Still.\n")])
        );
    }
    let gone: Vec<_> = (held(c, "wren").into_iter())
        .filter(|(i, _)| i.erased.is_some())
        .collect();
    assert_eq!(gone.len(), 2);
    assert!(gone.iter().all(|(_, text)| text.is_none()));
    let tag = &write::list(&c.store).unwrap().tags[0];
    assert_eq!((tag.sessions, tag.erased), (4, 2));
}

/// Two frames never part a new text from the old one's tombstone: with a frame a note, a run stopped after its first frame
/// has changed that one whole and left the other whole, and the next run goes on. A run told to stop at once writes nothing.
#[tokio::test]
async fn a_run_cut_between_two_frames_leaves_each_note_whole() {
    let wren = folder(&[("memory/a.md", "A1.\n"), ("memory/b.md", "B1.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    run(c).await;
    put(&wren, "memory/a.md", "A2.\n");
    put(&wren, "memory/b.md", "B2.\n");
    let f = Folder {
        agent: "wren".into(),
        dir: wren.path().to_path_buf(),
        sensitivity: "company-confidential".into(),
        also: Vec::new(),
    };
    let none = Cuts::none();
    let at = &mut At::new(&c.store, &c.episodes);
    let before = c.store.last_position();
    let took = notes_sync::take_in(at, &f, "t", (&[], &none), || true, 1).unwrap();
    assert!(took.run.error.is_some());
    assert_eq!(c.store.last_position(), before);
    let written = || c.store.last_position() > before;
    let took = notes_sync::take_in(at, &f, "t", (&[], &none), written, 1).unwrap();
    assert_eq!(took.run.changed, 1);
    assert_eq!(took.forget.len(), 1);
    assert!(took.run.error.unwrap().contains("the next sync goes on"));
    assert_eq!(
        texts(c, "wren"),
        pairs(&[("memory/a.md", "A2.\n"), ("memory/b.md", "B1.\n")])
    );
    let next = run(c).await;
    assert_eq!(
        (next.agents["wren"].changed, next.agents["wren"].same),
        (1, 1)
    );
    assert_eq!(
        texts(c, "wren"),
        pairs(&[("memory/a.md", "A2.\n"), ("memory/b.md", "B2.\n")])
    );
}

/// The reads end too when they are told to: at every point where a run may first be stopped, it stops there, says so, and
/// what is held is whole; and the run after it finishes.
#[tokio::test]
async fn a_run_may_be_stopped_at_every_point_of_its_reads() {
    let wren = folder(&[("memory/a.md", "A1.\n"), ("memory/b.md", "B1.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    let old = [older(1, "wren", "memory/b.md", &["B1."])];
    assert_eq!(import(c, lines(&old)).await.imported, 1);
    let f = Folder {
        agent: "wren".into(),
        dir: wren.path().to_path_buf(),
        sensitivity: "company-confidential".into(),
        also: Vec::new(),
    };
    let none = Cuts::none();
    let mut stops = 0;
    loop {
        let asked = std::cell::Cell::new(0);
        let stopping = || {
            asked.set(asked.get() + 1);
            asked.get() > stops
        };
        let at = &mut At::new(&c.store, &c.episodes);
        let took = notes_sync::take(at, &f, "t", (&[], &none), stopping).unwrap();
        if took.run.error.is_none() {
            assert_eq!((took.run.new + took.run.same, took.run.elsewhere), (1, 1));
            break;
        }
        // Its last question comes with the first note taken: that one is written, whole.
        let got = texts(c, "wren");
        let whole = got.is_empty() || got == pairs(&[("memory/a.md", "A1.\n")]);
        assert!(whole, "stopped at question {stops}: {got:?}");
        stops += 1;
    }
    // Two files, two notes, two pages of the imports or more, the import's one candidate, and the one to write.
    assert!(stops >= 7, "only {stops} places to stop at");
    assert_eq!(texts(c, "wren"), pairs(&[("memory/a.md", "A1.\n")]));
}

/// Two runs at once take turns, and each reads in its own: one that waited writes what the file says now, not what it said
/// when it began to wait.
#[tokio::test]
async fn a_run_that_waited_reads_the_files_after_its_wait() {
    let wren = folder(&[("memory/a.md", "Old.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    let f = Folder {
        agent: "wren".into(),
        dir: wren.path().to_path_buf(),
        sensitivity: "company-confidential".into(),
        also: Vec::new(),
    };
    std::thread::scope(|s| {
        let turn = write::ONE.lock().unwrap();
        let waits = s.spawn(|| {
            let none = Cuts::none();
            let at = &mut At::new(&c.store, &c.episodes);
            notes_sync::take(at, &f, "t", (&[], &none), || false).unwrap()
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        put(&wren, "memory/a.md", "New.\n");
        drop(turn);
        assert_eq!(waits.join().unwrap().run.new, 1);
    });
    assert_eq!(texts(c, "wren"), pairs(&[("memory/a.md", "New.\n")]));
}

/// A file that went takes no memory away; one that is there and cannot be read now is not called gone.
#[tokio::test]
async fn a_note_whose_file_is_gone_stays() {
    let wren = folder(&[("memory/a.md", "Kept.\n"), ("memory/b.md", "Emptied.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    run(c).await;
    std::fs::remove_file(wren.path().join("memory/a.md")).unwrap();
    put(&wren, "memory/b.md", "\n");
    let got = run(c).await;
    let want = AgentRun {
        gone: 1,
        left_out: 1,
        ..AgentRun::default()
    };
    assert_eq!(got.agents["wren"], want);
    assert_eq!(
        texts(c, "wren"),
        pairs(&[("memory/a.md", "Kept.\n"), ("memory/b.md", "Emptied.\n")])
    );
}

/// A folder named beside `memory/` is read by the same rules: its notes with the agent and its label, a changed one in the
/// older one's place, one named like a key left out, nothing below it, and one whose file went kept. A folder named that is not
/// there is said, and the rest comes in.
#[tokio::test]
async fn a_folder_named_beside_memory_follows_the_same_rules() {
    let wren = folder(&[
        ("memory/a.md", "Mended the net.\n"),
        ("refs/lantern.md", "Run the gate first.\n"),
        ("refs/quill.md", "Small commits.\n"),
        ("refs/token-list.md", "Not read.\n"),
        ("refs/old/x.md", "Below.\n"),
        ("plans/p.md", "Not asked for.\n"),
    ]);
    let named = NotesFolder {
        notes_dir: wren.path().display().to_string(),
        sensitivity: "personal".into(),
        also: vec!["refs".into(), "charts".into()],
    };
    let r = rig_with(MemoryMode::Live, move |c| {
        c.import.notes.folders = [("wren".to_string(), named)].into();
    });
    let c = &r.core;
    let first = run(c).await;
    let got = &first.agents["wren"];
    assert_eq!((got.new, got.left_out), (3, 1));
    let warned = first.warning().unwrap();
    assert!(
        warned.contains("wren: its folder charts is not there"),
        "{warned}"
    );
    put(&wren, "refs/lantern.md", "Run the gate last.\n");
    std::fs::remove_file(wren.path().join("refs/quill.md")).unwrap();
    let got = run(c).await.agents["wren"].clone();
    assert_eq!((got.changed, got.same, got.gone), (1, 1, 1));
    assert_eq!(
        texts(c, "wren"),
        pairs(&[
            ("memory/a.md", "Mended the net.\n"),
            ("refs/lantern.md", "Run the gate last.\n"),
            ("refs/quill.md", "Small commits.\n"),
        ])
    );
    assert!((held(c, "wren").iter()).all(|(i, _)| i.labels.sensitivity == "personal"));
    // The folder named is enough: an agent that keeps neither of the two others is read all the same.
    std::fs::remove_dir_all(wren.path().join("memory")).unwrap();
    put(&wren, "refs/reef.md", "Mind the tide.\n");
    let got = run(c).await.agents["wren"].clone();
    assert_eq!((got.new, got.same), (1, 1));
}

/// What the owner erased stays out, changed or not; a note he has not seen comes in.
#[tokio::test]
async fn a_note_the_owner_erased_stays_out() {
    let wren = folder(&[("memory/a.md", "Private after all.\n")]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    run(c).await;
    write::erase(&c.store, &tag_of("wren"), None, "the owner").unwrap();
    put(&wren, "memory/a.md", "Private after all, and more.\n");
    put(&wren, "memory/b.md", "Another.\n");
    let got = run(c).await;
    assert_eq!((got.agents["wren"].erased, got.agents["wren"].new), (1, 1));
    assert_eq!(texts(c, "wren"), pairs(&[("memory/b.md", "Another.\n")]));
}

/// A changed label is a change: the same text is held again under the new one, and only so.
#[tokio::test]
async fn a_changed_label_is_carried_to_every_note() {
    let wren = folder(&[("memory/a.md", "Mine.\n")]);
    let r = rig(&[("wren", wren.path(), "personal")]);
    let c = &r.core;
    let f = Folder {
        agent: "wren".into(),
        dir: wren.path().to_path_buf(),
        sensitivity: "company-confidential".into(),
        also: Vec::new(),
    };
    let none = Cuts::none();
    let at = &mut At::new(&c.store, &c.episodes);
    notes_sync::take(at, &f, "t", (&[], &none), || false).unwrap();
    assert_eq!(run(c).await.agents["wren"].changed, 1);
    let live: Vec<_> = (held(c, "wren").into_iter())
        .filter(|(i, _)| i.erased.is_none())
        .map(|(i, t)| (i.labels.sensitivity, t.unwrap()))
        .collect();
    assert_eq!(live, pairs(&[("personal", "Mine.\n")]));
}

/// An older import's episode of `agent`'s file `name`, its text cut into `parts`.
fn older(n: u64, agent: &str, name: &str, parts: &[&str]) -> Value {
    let messages: Vec<Value> = (parts.iter().enumerate())
        .map(|(i, text)| {
            json!({"idx": i, "time": "2026-10-01T00:00:00Z", "author": "agent:wren", "integrity": "agent",
                   "text": text, "unit": format!("{name}#{i}"), "sha256": format!("{:064x}", n * 100 + i as u64)})
        })
        .collect();
    let mut v = json!({
        "format": 1, "import_tag": "older-2026-10", "episode_id": format!("ep_{n:064x}"),
        "source": "workspace", "agent": agent, "place": {"kind": "file", "name": name, "id": null},
        "as_of": {"start": "2026-10-01T00:00:00Z", "end": "2026-10-01T00:00:00Z"},
        "labels": {"sensitivity": "personal", "partner": null, "topic": [], "book_hint": null,
                   "credential_redacted": false},
        "summary": null, "messages": messages,
    });
    v["hash"] = json!(episode::hash_of(&v));
    v
}

/// What an earlier import holds is not brought in twice: whole or in pieces, whatever its spaces, for this agent. Another
/// agent's same words are another note. When such a note changes, its text comes in and the older import stays.
#[tokio::test]
async fn what_an_older_import_holds_is_not_doubled() {
    let wren = folder(&[
        ("memory/whole.md", "All of it.\n"),
        (
            "memory/cut.md",
            "# One\n\nFirst half.\n\n# Two\n\nSecond half.\n",
        ),
        ("memory/finch.md", "Said by both.\n"),
        ("memory/grown.md", "Then. And now.\n"),
    ]);
    let r = rig(&[("wren", wren.path(), "company-confidential")]);
    let c = &r.core;
    let old = [
        older(1, "Wren", "memory/whole.md", &["All of it."]),
        older(
            2,
            "wren",
            "notes/cut.md",
            &["# One\nFirst half.", "# Two\nSecond half."],
        ),
        older(3, "finch", "memory/finch.md", &["Said by both.\n"]),
        older(4, "wren", "memory/grown.md", &["Then."]),
    ];
    let got = import(c, lines(&old)).await;
    assert_eq!(got.imported, 4, "{:?}", got.rejected);
    let first = run(c).await;
    assert_eq!(
        (first.agents["wren"].elsewhere, first.agents["wren"].new),
        (2, 2)
    );
    assert_eq!(
        texts(c, "wren"),
        pairs(&[
            ("memory/finch.md", "Said by both.\n"),
            ("memory/grown.md", "Then. And now.\n"),
        ])
    );
    put(&wren, "memory/whole.md", "All of it, and a line.\n");
    let next = run(c).await;
    let at = &next.agents["wren"];
    assert_eq!((at.elsewhere, at.new, at.same), (1, 1, 2));
    let tags = write::list(&c.store).unwrap().tags;
    let older = tags.iter().find(|t| t.tag == "older-2026-10").unwrap();
    assert_eq!((older.sessions, older.erased), (4, 0));
    // It goes back to what the older import holds: the newer text goes, and the older import holds the note again, tonight
    // and tomorrow; and it may change again.
    put(&wren, "memory/whole.md", "All of it.\n");
    assert_eq!(run(c).await.agents["wren"].changed, 1);
    let quiet = run(c).await.agents["wren"].clone();
    assert_eq!((quiet.elsewhere, quiet.same, quiet.erased), (2, 2, 0));
    assert_eq!(texts(c, "wren").len(), 2);
    put(&wren, "memory/whole.md", "All of it, once more.\n");
    assert_eq!(run(c).await.agents["wren"].new, 1);
    assert_eq!(texts(c, "wren").len(), 3);
    let tags = write::list(&c.store).unwrap().tags;
    let own = tags.iter().find(|t| t.tag == tag_of("wren")).unwrap();
    assert_eq!((own.sessions, own.erased), (4, 1));
}

/// A link is not followed, a path on the floor is not read, and a folder that is not there is said for its own agent while
/// the other's notes come in.
#[tokio::test]
async fn what_must_not_be_read_is_not_and_one_agents_trouble_is_its_own() {
    let outside = folder(&[("held.md", "Outside the folder.\n")]);
    let wren = folder(&[
        ("memory/a.md", "Hers.\n"),
        ("memory/guarded.md", "Guarded.\n"),
    ]);
    let link = wren.path().join("memory/link.md");
    std::os::unix::fs::symlink(outside.path().join("held.md"), link).unwrap();
    let away = outside.path().join("nowhere");
    let r = rig(&[
        ("finch", &away, "personal"),
        ("plover", outside.path(), "personal"),
        ("wren", wren.path(), "company-confidential"),
    ]);
    let c = &r.core;
    let got = run(c).await;
    assert_eq!(
        (got.agents["wren"].new, got.agents["wren"].left_out),
        (2, 1)
    );
    let why = got.warning().unwrap();
    assert!(
        why.contains("finch: ") && why.contains("could not be opened"),
        "{why}"
    );
    assert!(
        why.contains("plover: ") && why.contains("holds neither"),
        "{why}"
    );
    assert!(texts(c, "wren").iter().all(|(_, t)| !t.contains("Outside")));

    let f = Folder {
        agent: "tern".into(),
        dir: wren.path().to_path_buf(),
        sensitivity: "personal".into(),
        also: Vec::new(),
    };
    let floor = [wren
        .path()
        .canonicalize()
        .unwrap()
        .join("memory/guarded.md")];
    let none = Cuts::none();
    let at = &mut At::new(&c.store, &c.episodes);
    let took = notes_sync::take(at, &f, "t", (&floor, &none), || false).unwrap();
    assert_eq!((took.run.new, took.run.left_out), (1, 2));
    assert_eq!(texts(c, "tern"), pairs(&[("memory/a.md", "Hers.\n")]));
}

/// A night's record brings the notes in, also when the sessions' own half failed, and its result and health say what came
/// of them; the sync's own failure is the warning said first.
#[tokio::test]
async fn a_nights_record_brings_them_in_and_health_says_so() {
    let wren = folder(&[("memory/a.md", "Tonight's.\n")]);
    let r = rig(&[("wren", wren.path(), "personal")]);
    let c = &r.core;
    let failed = ImportSyncRecord {
        error: Some("no python3".into()),
        ..ImportSyncRecord::default()
    };
    let got = record(c, &failed).await.sync;
    assert_eq!(
        got.notes.as_deref(),
        Some("1 new, 0 changed, 0 as they were")
    );
    assert!(got.warn.unwrap().contains("no python3"));
    std::fs::remove_dir_all(wren.path().join("memory")).unwrap();
    record(c, &ImportSyncRecord::default()).await;
    let h = c.health().imported.sync.unwrap();
    assert!(
        h.warn.unwrap().contains("wren: "),
        "its folder holds nothing now"
    );
    assert_eq!(texts(c, "wren").len(), 1, "and nothing was taken away");
}

/// The line a sync asked for in a conversation ends with.
#[test]
fn the_finished_line_says_what_came_of_the_notes() {
    let ok = Ran {
        code: Some(0),
        ..Ran::default()
    };
    let (before, after) = (
        SyncState::default(),
        SyncState {
            at_ms: 9,
            ..SyncState::default()
        },
    );
    let mut last = LastRun::default();
    last.agents.insert(
        "wren".into(),
        AgentRun {
            same: 3,
            elsewhere: 2,
            gone: 1,
            ..AgentRun::default()
        },
    );
    assert_eq!(
        finished_with(&ok, &before, &after, Some(&last)),
        "The OpenClaw sync finished: nothing new to import. The agents' notes: 0 new, 0 changed, 5 as they were; 1 kept \
         whose file is gone."
    );
    last.agents.get_mut("wren").unwrap().changed = 1;
    last.agents.get_mut("wren").unwrap().error = Some("stopped".into());
    let said = finished_with(&ok, &before, &after, Some(&last));
    assert!(
        said.starts_with("The OpenClaw sync finished: no new conversation."),
        "{said}"
    );
    assert!(
        said.ends_with("But not all agents' notes were read: wren: stopped."),
        "{said}"
    );
}

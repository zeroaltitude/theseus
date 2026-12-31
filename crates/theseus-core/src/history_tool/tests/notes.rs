//! The agents' own notes by agent and by date (`history_tool::notes`, build 319), through the whole core: listed newest first,
//! each agent's newest at once, kept to a span, paged; searched by words, where the conversation that holds the same words
//! stays out; named by the persona too; and refused, never read wider, when a call contradicts itself.

use std::sync::Arc;

use serde_json::{json, Value};

use super::super::notes::PAGE;
use super::{answer, args, noon_nov, pov, Board, HERE};
use crate::config::import::NotesFolder;
use crate::tests_imports::{episode, import, index_over};
use crate::tests_places::Rig;
use crate::view::Present;

/// A day's noon in November 2026 as the lines write it.
fn day(n: u64) -> String {
    crate::history_tool::page::when(noon_nov(n))
}

/// One note as its agent's folder has it: the agent, the file, when it was last written, its words.
type Kept<'a> = (&'a str, &'a str, u64, &'a str);

struct Coast {
    r: Rig,
    me: String,
    /// Each agent's folder; the persona `wren` came from the one the settings name for the agent `main`.
    dir: tempfile::TempDir,
}

impl Coast {
    /// The notes of three agents, brought in by the sync, and a conversation that holds the words of one of them.
    async fn new(more: &[(String, u64)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let put = |(agent, rel, at_ms, text): Kept<'_>| {
            let p = dir.path().join(agent).join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(at_ms);
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(at).unwrap();
        };
        let lamp = "# 14\n\nthe lamp was mended at dusk\n";
        for n in [
            (
                "main",
                "MEMORY.md",
                noon_nov(12),
                "- The tide table hangs north.\n",
            ),
            ("finch", "memory/2026-11-14.md", noon_nov(14), lamp),
            (
                "finch",
                "memory/2026-11-16.md",
                noon_nov(16),
                "# 16\n\nThe nets are dry.\n",
            ),
            (
                "tern",
                "memory/2026-11-15.md",
                noon_nov(15),
                "# 15\n\nA quiet day.\n",
            ),
        ] {
            put(n);
        }
        for (rel, at_ms) in more {
            put(("tern", rel, *at_ms, "Low water.\n"));
        }
        let agents = ["main", "finch", "tern"];
        let named = agents.map(|a| {
            let f = NotesFolder {
                notes_dir: dir.path().join(a).display().to_string(),
                sensitivity: "personal".into(),
                also: Vec::new(),
            };
            (a.to_string(), f)
        });
        let r = crate::tests_places::rig_with(|c| {
            c.memory.mode = crate::config::MemoryMode::Live;
            c.import.notes.folders = named.into();
        });
        let said = "the lamp was mended at dusk";
        let mut ids = import(
            &r.core,
            &[episode(0, "personal", "2026-11-15T18:00:00Z", said)],
        );
        r.core.notes_sync("the test", || false).await.unwrap();
        for a in agents {
            let tag = crate::import::notes_sync::tag_of(a);
            let of = crate::import::write::sessions_of_tag(&r.core.store, &tag, &|| false);
            ids.extend(of.unwrap().unwrap().into_keys());
        }
        r.core.runner.memory.set_ask(index_over(&r.core, ids));
        let me = crate::tests_places::session(&r.core, None);
        Self { r, me, dir }
    }

    async fn ask(&self, v: Value) -> Result<String, String> {
        let at = crate::view::PointOfView {
            now_ms: noon_nov(22),
            ..pov(HERE, Present::Open)
        };
        let board = Board::default();
        answer(&self.r.core, &board, (&self.me, "t"), &at, &args(v))
            .await
            .map(|o| o.text)
    }
}

/// The page's lines, each `when · agent · file`, without the heading's.
fn lines(page: &str) -> Vec<String> {
    (page.lines())
        .filter(|l| l.starts_with("- ") && l.contains(": \u{ab}"))
        .map(|l| l[2..].split(": \u{ab}").next().unwrap().to_string())
        .collect()
}

/// One agent's notes, newest first, whatever case its name is asked in; the span keeps those of its days; an agent with none
/// in it is told so, and one that is not known is refused with the names there are.
#[tokio::test]
async fn an_agents_notes_are_listed_newest_first() {
    let c = Coast::new(&[]).await;
    let page = c.ask(json!({"notes": "Finch"})).await.unwrap();
    let both = [
        format!("{} · finch · memory/2026-11-16.md", day(16)),
        format!("{} · finch · memory/2026-11-14.md", day(14)),
    ];
    assert_eq!(lines(&page), both);
    assert!(
        page.starts_with("context.history: the notes of finch, newest first."),
        "{page}"
    );
    assert!(
        page.contains("# 16 The nets are dry.") && page.contains("ses_"),
        "{page}"
    );
    let on = json!({"notes": "finch", "when": "2026-11-14"});
    let page = c.ask(on).await.unwrap();
    assert_eq!(lines(&page), both[1..]);
    let since = json!({"notes": "finch", "from": "2026-11-15"});
    assert_eq!(lines(&c.ask(since).await.unwrap()), both[..1]);
    let none = c
        .ask(json!({"notes": "tern", "when": "2026-11-14"}))
        .await
        .unwrap();
    assert!(
        lines(&none).is_empty() && none.contains("No note."),
        "{none}"
    );
    let e = c.ask(json!({"notes": "gull"})).await.unwrap_err();
    assert!(
        e.contains("no notes of gull are held") && e.contains("finch, tern, main"),
        "{e}"
    );
}

/// Every agent's: each one's newest stands above the list in one call, and the list goes on past a page.
#[tokio::test]
async fn the_newest_note_of_each_agent_is_one_call() {
    let many: Vec<(String, u64)> = (0..PAGE)
        .map(|n| (format!("memory/t{n}.md"), noon_nov(11) + n))
        .collect();
    let c = Coast::new(&many).await;
    let page = c.ask(json!({"notes": "*"})).await.unwrap();
    let head = page.split("All of them:").next().unwrap();
    let newest: Vec<&str> = head.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(newest.len(), 3, "{page}");
    let wants = [
        format!("- finch · {} · memory/2026-11-16.md · ses_", day(16)),
        format!("- tern · {} · memory/2026-11-15.md · ses_", day(15)),
        format!("- main · {} · MEMORY.md · ses_", day(12)),
    ];
    for (line, want) in newest.iter().zip(wants) {
        assert!(line.starts_with(&want), "{line}");
    }
    let first = lines(&page);
    assert_eq!(first.len() as u64, PAGE);
    assert!(first[0].contains("2026-11-16.md") && first[1].contains("2026-11-15.md"));
    let next = json!({"at_ms": PAGE, "turn_id": "notes:*"});
    let rest = c
        .ask(json!({"notes": "*", "before": next.clone()}))
        .await
        .unwrap();
    assert_eq!(lines(&rest).len(), 4);
    assert!(!rest.contains("The newest of each"), "{rest}");
    // Another list's position is no position here.
    let e = c.ask(json!({"notes": "finch", "before": next})).await;
    assert!(e.unwrap_err().contains("not a position of this list"));
}

/// Words are searched in the notes asked for alone: the conversation with the same words, which an import search finds first,
/// stays out, and so do the other agents' notes.
#[tokio::test]
async fn words_are_searched_in_that_agents_notes_alone() {
    let c = Coast::new(&[]).await;
    let words = "the lamp was mended at dusk";
    let wide = c
        .ask(json!({"place": "import", "words": words}))
        .await
        .unwrap();
    assert!(wide.contains("Message 0: the lamp was mended"), "{wide}");
    let page = c
        .ask(json!({"notes": "finch", "words": words}))
        .await
        .unwrap();
    assert!(
        page.starts_with("context.history: the notes of finch for \u{ab}the lamp"),
        "{page}"
    );
    let got = lines(&page);
    assert_eq!(got.len(), 2, "{page}");
    assert!(got.iter().all(|l| l.contains(" · finch · ")), "{got:?}");
    let every = c.ask(json!({"notes": "*", "words": words})).await.unwrap();
    assert_eq!(lines(&every).len(), 4);
    assert!(!every.contains("Message 0"), "{every}");
}

/// A persona's name finds the notes of the agent whose folder its files came from.
#[tokio::test]
async fn a_personas_name_finds_its_agents_notes() {
    let c = Coast::new(&[]).await;
    assert!(c.ask(json!({"notes": "wren"})).await.is_err());
    std::fs::write(c.dir.path().join("main/SOUL.md"), "You are Wren.\n").unwrap();
    let p = theseus_protocol::PersonaImportParams {
        from: c.dir.path().join("main").display().to_string(),
        name: "wren".into(),
        ..Default::default()
    };
    let core: &Arc<crate::Core> = &c.r.core;
    core.persona_import(&p, core.persona_look(&p).unwrap())
        .unwrap();
    let page = c.ask(json!({"notes": "Wren"})).await.unwrap();
    assert_eq!(lines(&page), [format!("{} · main · MEMORY.md", day(12))]);
}

/// What contradicts `notes` is refused by its name; what narrows an import search narrows the notes.
#[tokio::test]
async fn what_contradicts_notes_is_refused() {
    let c = Coast::new(&[]).await;
    for (with, v) in [
        ("open", json!({"notes": "finch", "open": "ses_x"})),
        ("raw", json!({"notes": "finch", "raw": "lamp"})),
        ("source", json!({"notes": "finch", "source": "wiki"})),
        ("place", json!({"notes": "finch", "place": "dm:1"})),
    ] {
        let e = c.ask(v).await.unwrap_err();
        assert!(e.contains(&format!("{with} reads something else")), "{e}");
    }
    let e = c.ask(json!({"notes": " "})).await.unwrap_err();
    assert!(e.contains("notes is empty"), "{e}");
    let page = c
        .ask(json!({"notes": "finch", "exclude": "personal"}))
        .await;
    let page = page.unwrap();
    assert!(lines(&page).is_empty(), "{page}");
    assert!(
        page.contains("2 notes were left out of this page"),
        "{page}"
    );
    for kept in [
        json!({"notes": "finch", "place": "import", "include": "personal"}),
        json!({"notes": "finch", "include": "personal"}),
        json!({"notes": "finch", "include": "personal", "words": "the nets"}),
    ] {
        assert_eq!(lines(&c.ask(kept).await.unwrap()).len(), 2);
    }
    // The newest of each leaves out what the list does.
    for none in [
        json!({"notes": "*", "exclude": "personal"}),
        json!({"notes": "*", "include": "public"}),
    ] {
        let page = c.ask(none).await.unwrap();
        assert!(
            !page.contains("ses_") && !page.contains("The newest of each"),
            "{page}"
        );
    }
}

//! A notes directory read by the daemon (issue 127): the same walk and the same episodes as `scripts/notes-export.py`
//! (one note one episode, source `agent-notes`, its id over the source, the note's path and its text, its hash the
//! pipeline's canonical one), so the import tool and the terminal's `theseus import notes` write the same thing.
//!
//! What it leaves out, and counts, as the exporter does: a dotfile or a dotted directory, a file whose extension is
//! not a prose note's ([`EXT`]), one over [`MAX_BYTES`], one that is not UTF-8, an empty one, and one whose name reads
//! as a secret store. It reads only, and it never follows a link: each directory and file is opened through its
//! parent's open handle with no link followed, so a link, or a directory swapped for one mid-walk, reads nothing.

use std::fs::File;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::episode::NOTES_SOURCE;

/// The extensions taken: prose notes, nothing executable.
pub const EXT: [&str; 4] = ["md", "markdown", "txt", "rst"];
/// A file's longest text, in bytes. A note past this is a dump, not a note.
pub const MAX_BYTES: u64 = 256 * 1024;
/// The most notes one walk takes: a directory past it is no notes directory.
pub const MAX_NOTES: usize = 2000;

const SECRET_NAMES: [&str; 7] = [
    "secret",
    "token",
    "credential",
    "password",
    "passwd",
    "apikey",
    "api_key",
];
const SECRET_WHOLE: [&str; 5] = [".env", "id_rsa", "id_ed25519", ".netrc", ".htpasswd"];
const SECRET_SUFFIX: [&str; 5] = [".pem", ".key", ".p12", ".pfx", ".jks"];

/// One note: its path under the root (`/`-separated), its text and its modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub rel: String,
    pub text: String,
    pub mtime_ms: u64,
}

impl Note {
    /// The sha256 of its text, as its message carries it.
    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(self.text.as_bytes()))
    }
}

/// A walk: the notes taken, in path order, and what was left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walked {
    pub notes: Vec<Note>,
    pub too_big: u32,
    pub empty: u32,
    pub unreadable: u32,
    pub secret_name: u32,
    /// Past [`MAX_NOTES`]: the walk stopped there.
    pub cut: bool,
    /// The folders asked for by name that are not there ([`agent_notes`]'s `also`).
    pub missing: Vec<String>,
}

/// Whether a file of this name is taken to hold a key: it is left out by its name alone.
pub(crate) fn looks_like_a_secret(name: &str) -> bool {
    let n = name.to_lowercase();
    SECRET_WHOLE.contains(&n.as_str())
        || SECRET_SUFFIX.iter().any(|s| n.ends_with(s))
        || SECRET_NAMES.iter().any(|s| n.contains(s))
}

/// `name` inside the directory `dir` is open on, opened without following a link at the last step: the step
/// goes through the directory's own handle (`/proc/self/fd/<n>`, which names the open directory itself, not a
/// path that could be swapped), so no link anywhere in the walk is followed (issue 128's review, round 1). A
/// directory is opened as one; a file without blocking, so a pipe named like a note cannot hold the walk.
fn open_in(dir: &File, name: &str, want_dir: bool) -> std::io::Result<File> {
    let flags = libc::O_NOFOLLOW
        | libc::O_CLOEXEC
        | if want_dir {
            libc::O_DIRECTORY
        } else {
            libc::O_NONBLOCK
        };
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(format!("/proc/self/fd/{}/{name}", dir.as_raw_fd()))
}

/// Where the open `f` really is.
fn real_path(f: &File) -> std::io::Result<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd()))
}

/// The open root `root`, not a link, and where it really is.
pub fn open_root(root: &Path) -> std::io::Result<(File, PathBuf)> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(root)?;
    let real = real_path(&f)?;
    Ok((f, real))
}

/// The note `rel` (`/`-separated, under the open root `root`), opened step by step without following a link.
fn open_rel(root: &File, rel: &str) -> std::io::Result<File> {
    let parts: Vec<&str> = rel.split('/').collect();
    let (last, dirs) = parts.split_last().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut held: Option<File> = None;
    for d in dirs {
        let next = open_in(held.as_ref().unwrap_or(root), d, true)?;
        held = Some(next);
    }
    open_in(held.as_ref().unwrap_or(root), last, false)
}

/// Walk `root`: every note under it, sorted by path. Nothing it reads is outside `root`: every directory and file is
/// opened through its parent's handle without following a link, and a file must be a regular file once open.
pub fn walk(root: &Path) -> std::io::Result<Walked> {
    let (top, _) = open_root(root)?;
    walk_open(&top)
}

/// [`walk`], of the open root `top`.
pub fn walk_open(top: &File) -> std::io::Result<Walked> {
    let mut out = Walked::default();
    let mut found: Vec<String> = Vec::new();
    let mut stack: Vec<(Option<File>, String)> = vec![(None, String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let at = dir.as_ref().unwrap_or(top);
        let listed = std::fs::read_dir(format!("/proc/self/fd/{}", at.as_raw_fd()))?;
        let mut entries: Vec<_> = listed.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let Ok(name) = e.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            // A link is not followed: a note is a file of this directory.
            let Ok(kind) = e.file_type() else { continue };
            let here = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                if let Ok(d) = open_in(at, &name, true) {
                    stack.push((Some(d), here));
                }
            } else if kind.is_file() {
                let ext = name
                    .rsplit_once('.')
                    .map(|(_, x)| x.to_lowercase())
                    .unwrap_or_default();
                if EXT.contains(&ext.as_str()) {
                    found.push(here);
                }
            }
        }
    }
    found.sort();
    for rel in found {
        if !read_note(top, rel, &mut out) {
            break;
        }
    }
    Ok(out)
}

/// The note `rel` under the open root `top`, read into `out`, or counted there as left out. False once `out` holds
/// [`MAX_NOTES`]: nothing more is read.
fn read_note(top: &File, rel: String, out: &mut Walked) -> bool {
    if out.notes.len() >= MAX_NOTES {
        out.cut = true;
        return false;
    }
    if looks_like_a_secret(rel.rsplit('/').next().unwrap_or(&rel)) {
        out.secret_name += 1;
        return true;
    }
    let opened = open_rel(top, &rel).and_then(|f| f.metadata().map(|md| (f, md)));
    let Ok((mut f, md)) = opened else {
        out.unreadable += 1;
        return true;
    };
    if !md.is_file() {
        out.unreadable += 1;
        return true;
    }
    if md.len() > MAX_BYTES {
        out.too_big += 1;
        return true;
    }
    let mut raw = Vec::new();
    let read = (&mut f).take(MAX_BYTES + 1).read_to_end(&mut raw);
    if read.is_err() || raw.len() as u64 > MAX_BYTES {
        out.unreadable += 1;
        return true;
    }
    let Ok(text) = String::from_utf8(raw) else {
        out.unreadable += 1;
        return true;
    };
    if text.trim().is_empty() {
        out.empty += 1;
        return true;
    }
    let mtime_ms = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    out.notes.push(Note {
        rel,
        text,
        mtime_ms,
    });
    true
}

/// One file asked for by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum One {
    /// Nothing of that name is there.
    Gone,
    /// It is there and is no text to take: a link, no file, not UTF-8, empty, or over [`MAX_BYTES`].
    Unread,
    Text(String),
}

/// The file `rel` under the open root `top`, read as a note is.
pub fn read_one(top: &File, rel: &str) -> One {
    if let Err(e) = open_rel(top, rel) {
        return match e.kind() {
            std::io::ErrorKind::NotFound => One::Gone,
            _ => One::Unread,
        };
    }
    let mut out = Walked::default();
    read_note(top, rel.to_string(), &mut out);
    (out.notes.pop()).map_or(One::Unread, |n| One::Text(n.text))
}

/// The file at the top of an agent's folder that [`agent_notes`] takes.
pub const TOP_NOTE: &str = "MEMORY.md";
/// The folder in an agent's folder whose own `*.md` files [`agent_notes`] takes, and nothing below it.
pub const NOTES_IN: &str = "memory";

/// The `*.md` files directly in the folder `name` of the open `top`, by their paths under it.
fn md_in(top: &File, name: &str, found: &mut Vec<String>) -> std::io::Result<()> {
    let dir = open_in(top, name, true)?;
    for e in std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
        let Ok(file) = e?.file_name().into_string() else {
            continue;
        };
        // A folder, a link or a pipe of such a name is refused where it is opened (`read_note`).
        if file.ends_with(".md") && !file.starts_with('.') {
            found.push(format!("{name}/{file}"));
        }
    }
    Ok(())
}

/// An agent's own notes in its open folder `top`: [`TOP_NOTE`] and [`NOTES_IN`]`/*.md`, the `*.md` files of the folders
/// `also` names, and nothing else of the folder. One of `also` that is not there is named in the walk (`missing`).
/// `guarded` names the paths (under `top`) that are not read, whatever they hold: they count as unreadable. Beside what
/// was read, every such file's path, so a note that is there and could not be read is not taken for one that went.
/// None of them there is an error: that folder is no agent's. None once `stopping`, asked before each file.
pub fn agent_notes(
    top: &File,
    also: &[String],
    guarded: impl Fn(&str) -> bool,
    stopping: impl Fn() -> bool,
) -> std::io::Result<Option<(Walked, Vec<String>)>> {
    let there = |name: &str| {
        std::fs::symlink_metadata(format!("/proc/self/fd/{}/{name}", top.as_raw_fd())).is_ok()
    };
    let mut found = Vec::new();
    if there(TOP_NOTE) {
        found.push(TOP_NOTE.to_string());
    }
    if there(NOTES_IN) {
        md_in(top, NOTES_IN, &mut found)?;
    }
    let mut out = Walked::default();
    for name in also {
        // Also one that is a link, or cannot be listed: the agent's other notes come in all the same.
        let mut its = Vec::new();
        match md_in(top, name, &mut its) {
            Ok(()) => found.append(&mut its),
            Err(_) => out.missing.push(name.clone()),
        }
    }
    let agents = there(TOP_NOTE) || there(NOTES_IN) || out.missing.len() < also.len();
    if !agents {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("it holds neither {TOP_NOTE} nor a folder {NOTES_IN}"),
        ));
    }
    found.sort();
    for rel in &found {
        if stopping() {
            return Ok(None);
        }
        if guarded(rel) {
            out.unreadable += 1;
        } else if !read_note(top, rel.clone(), &mut out) {
            break;
        }
    }
    Ok(Some((out, found)))
}

/// The time an episode line carries: `2026-12-14T01:02:03.456Z`, UTC.
fn iso(ms: u64) -> String {
    let secs = ms / 1000;
    let (y, m, d) = crate::wake::civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        ms % 1000
    )
}

/// The UTC day of `ms`, `2026-12-14`: an import tag's date.
pub fn day(ms: u64) -> String {
    iso(ms)[..10].to_string()
}

/// The note's episode id: `ep_` and the sha256 of the source, its path and its text, NUL-joined.
pub fn episode_id(rel: &str, text: &str) -> String {
    let h = Sha256::digest(format!("{NOTES_SOURCE}\0{rel}\0{text}").as_bytes());
    format!("ep_{}", hex::encode(h))
}

/// The note's episode, as the exporter writes it: one message holding the whole text, an agent's own writing,
/// sensitivity `company-confidential`, its parent directories as topics; its hash the pipeline's.
pub fn episode(note: &Note, tag: &str) -> Value {
    let topics: Vec<&str> = note
        .rel
        .split('/')
        .rev()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let id = episode_id(&note.rel, &note.text);
    built(note, tag, &id, (None, "company-confidential", &topics))
}

/// The note's episode as the nightly sync writes it (`notes_sync`): `agent`'s own, labelled `sensitivity`, with no topic.
/// Its id is over the agent and `version` too, how many texts of this note there have been: a note that goes back to an
/// older text is a new episode again, never the tombstone that text left.
pub fn agents_episode(
    note: &Note,
    tag: &str,
    (agent, sensitivity): (&str, &str),
    version: u64,
) -> Value {
    let (rel, text) = (&note.rel, &note.text);
    let of = format!("{NOTES_SOURCE}\0{agent}\0{rel}\0{version}\0{text}");
    let id = format!("ep_{}", hex::encode(Sha256::digest(of.as_bytes())));
    built(note, tag, &id, (Some(agent), sensitivity, &[]))
}

fn built(
    note: &Note,
    tag: &str,
    id: &str,
    (agent, sensitivity, topics): (Option<&str>, &str, &[&str]),
) -> Value {
    let when = iso(note.mtime_ms);
    let mut v = json!({
        "format": 1,
        "import_tag": tag,
        "episode_id": id,
        "source": NOTES_SOURCE,
        "agent": agent,
        "place": {"kind": "file", "name": note.rel, "id": Value::Null},
        "as_of": {"start": when, "end": when},
        "labels": {
            "sensitivity": sensitivity,
            "partner": Value::Null,
            "topic": topics,
            "book_hint": Value::Null,
            "credential_redacted": false,
        },
        "summary": Value::Null,
        "messages": [{
            "idx": 0,
            "time": when,
            "author": agent.map_or("agent".into(), |a| format!("agent:{a}")),
            "integrity": "agent",
            "text": note.text,
            "unit": note.rel,
            "sha256": note.sha256(),
        }],
    });
    v["hash"] = json!(super::episode::hash_of(&v));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_takes_prose_notes_and_counts_what_it_leaves_out() {
        let dir = tempfile::tempdir().unwrap();
        let p = |s: &str| dir.path().join(s);
        std::fs::create_dir_all(p("rules")).unwrap();
        std::fs::create_dir_all(p(".git")).unwrap();
        std::fs::write(p("rules/build.md"), "Always run the gate before a push.\n").unwrap();
        std::fs::write(p("2026-12-01.md"), "Pushed the branch.\n").unwrap();
        std::fs::write(p(".git/config.md"), "x\n").unwrap();
        std::fs::write(p("tool.sh"), "echo\n").unwrap();
        std::fs::write(p("empty.md"), "  \n").unwrap();
        std::fs::write(p("token-notes.md"), "abc\n").unwrap();
        std::fs::write(p("big.txt"), "x".repeat(MAX_BYTES as usize + 1)).unwrap();
        let w = walk(dir.path()).unwrap();
        let rels: Vec<&str> = w.notes.iter().map(|n| n.rel.as_str()).collect();
        assert_eq!(rels, ["2026-12-01.md", "rules/build.md"]);
        assert_eq!(
            (w.empty, w.secret_name, w.too_big, w.unreadable),
            (1, 1, 1, 0)
        );
    }

    /// No link is followed: a note that is a link, and a directory that is one, read nothing of where they point.
    #[test]
    fn a_link_is_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(
            outside.path().join("held.md"),
            "- Always keep this outside the walk, every time.\n",
        )
        .unwrap();
        let notes = dir.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("own.md"), "Mine.\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("held.md"), notes.join("linked.md"))
            .unwrap();
        std::os::unix::fs::symlink(outside.path(), notes.join("linked-dir")).unwrap();
        let w = walk(&notes).unwrap();
        let rels: Vec<&str> = w.notes.iter().map(|n| n.rel.as_str()).collect();
        assert_eq!(rels, ["own.md"]);
        assert!(w.notes.iter().all(|n| !n.text.contains("outside the walk")));
        // A root that is itself a link is refused.
        let link_root = dir.path().join("root-link");
        std::os::unix::fs::symlink(&notes, &link_root).unwrap();
        assert!(walk(&link_root).is_err());
        // And a file swapped for a link after the listing is not read either: the read opens it without following.
        let (top, real) = open_root(&notes).unwrap();
        assert_eq!(real, notes.canonicalize().unwrap());
        std::fs::remove_file(notes.join("own.md")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("held.md"), notes.join("own.md")).unwrap();
        assert!(open_rel(&top, "own.md").is_err());
    }

    /// An agent's folder: the two places and nothing else, a file that cannot be read still named, a guarded path unread,
    /// and nothing at all once it is told to stop.
    #[test]
    fn an_agents_folder_is_its_two_places_and_ends_when_told() {
        let dir = tempfile::tempdir().unwrap();
        let p = |s: &str| dir.path().join(s);
        std::fs::create_dir_all(p("memory/deep")).unwrap();
        std::fs::create_dir_all(p("refs/old")).unwrap();
        for (at, text) in [
            ("MEMORY.md", "Top.\n"),
            ("NOTES.md", "Not it.\n"),
            ("memory/a.md", "A.\n"),
            ("memory/b.md", " \n"),
            ("memory/c.md", "Guarded.\n"),
            ("memory/deep/d.md", "Below.\n"),
            ("refs/lantern.md", "How we work on it.\n"),
            ("refs/old/x.md", "Below.\n"),
        ] {
            std::fs::write(p(at), text).unwrap();
        }
        let (top, _) = open_root(dir.path()).unwrap();
        let guarded = |rel: &str| rel == "memory/c.md";
        let (w, there) = agent_notes(&top, &[], guarded, || false).unwrap().unwrap();
        let rels: Vec<&str> = w.notes.iter().map(|n| n.rel.as_str()).collect();
        assert_eq!(rels, ["MEMORY.md", "memory/a.md"]);
        assert_eq!((w.empty, w.unreadable), (1, 1));
        assert_eq!(
            there,
            ["MEMORY.md", "memory/a.md", "memory/b.md", "memory/c.md"]
        );
        assert!(agent_notes(&top, &[], guarded, || true).unwrap().is_none());
        // A folder it is told to read as well, and one that is not there.
        let also = ["refs".to_string(), "plans".to_string()];
        let (w, there) = agent_notes(&top, &also, guarded, || false)
            .unwrap()
            .unwrap();
        assert_eq!(w.notes.last().unwrap().rel, "refs/lantern.md");
        assert_eq!((w.notes.len(), there.len()), (3, 5));
        assert_eq!(w.missing, ["plans"]);
    }

    /// The episode the daemon builds reads as an episode, its hash the pipeline's, its id over its text.
    #[test]
    fn its_episode_reads_back() {
        let n = Note {
            rel: "rules/build.md".into(),
            text: "Always run the gate before a push.\n".into(),
            mtime_ms: 1_765_670_400_123,
        };
        let v = episode(&n, "notes-test");
        assert!(super::super::episode::hash_matches(
            &v,
            v["hash"].as_str().unwrap()
        ));
        assert_eq!(v["labels"]["topic"], json!(["rules"]));
        assert_eq!(v["as_of"]["start"], "2025-12-14T00:00:00.123Z");
        assert_eq!(v["episode_id"], json!(episode_id(&n.rel, &n.text)));
    }
}

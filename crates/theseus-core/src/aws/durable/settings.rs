//! The settings in the continuous copy: the files that make a lost machine whole again beside its store.
//!
//! - **Which files** is [`GO`], and only that; [`STAY`] has every other name of the state folder, each with its reason. A
//!   test reads the program's own sources and fails for a name that is on neither.
//! - **When**: at each of the tender's passes (a change of the log, or a minute), and nothing is read or sent when no file
//!   changed. The first pass waits until every secret is read or has failed: a value Theseus does not know yet cannot be
//!   taken out.
//! - **Where**: `settings/files/<sha256>` is a file as it goes, kept once for each text it ever had;
//!   `settings/sets/<when>.json` says which files belonged together ([`Set`]), and a row (`<deployment>#settings`, by time)
//!   names it, so the files of any earlier moment are found.
//! - **No secret's value goes** ([`fit`]): the settings hold references, and the loader refuses a value under `[secrets]`. A
//!   value that stands there anyway is replaced by [`LEFT_OUT`], and health and the restore name the setting, never the
//!   value. What the floor calls a secret, or a file named like a key, is not sent at all.
//! - **The way back** ([`restore`]) writes beside the restored store and over nothing: a file that is there already stays,
//!   and the copy's lies next to it.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_protocol::now_unix_ms;
use theseus_store::blocking;

use super::read::{Digest, Reader};
use super::{cursor, retry, rows, s3, Halt, Shipper};
use crate::arrangement::utc;
use crate::aws::value_shape::credential_shaped;
use crate::config::sensitivity::{key_reason, SECRET_REASON};
use crate::config::unshown::place as place_of;
use crate::config::{expand, known, Config};
use crate::import::notes_dir::looks_like_a_secret;
use crate::personas::Book;
use crate::scrub::shape::secret_shaped;
use crate::scrub::Scrubber;
use crate::secrets::{check_local, is_local, SecretBoard, SecretRef};

/// The settings' name in the copy, whatever file `--config` names.
const SETTINGS: &str = "theseus.toml";
const BINDINGS: &str = "bindings.toml";

/// What goes: the owner's own writing and Theseus's, which nothing else could make again. The pages of `[context] files`
/// and every persona's soul go too, wherever they are. Earlier versions are kept in S3, so a file's own copies (`bindings.toml.bak-…`) stay.
pub const GO: &[&str] = &[
    SETTINGS,
    crate::config_copy::FILE, // the daemon's copy of the settings, when they are a note in the vault
    BINDINGS,
    crate::project_context::USER_FILE, // the owner's instructions
    "personas",                        // each persona's soul, memory and card
    "persona",                         // the same, of an older build
];

/// What stays, and why (the test's half of the list); a name stands for its copies too (`store-cold-…`, `owner-proof.json`).
#[cfg(test)]
pub const STAY: &[(&str, &str)] = &[
    // The store goes by a road of its own. The sign-ins it holds (`store/mcp-oauth`) go by none.
    ("store", "its log and blobs are sent by themselves"),
    ("spool", "the store holds what came of it"),
    ("index", "built again from the store"),
    ("learning", "written again from the store"),
    ("packs", "written again from the store"),
    ("durability", "how far this machine's copy is"),
    ("outputs", "tools' whole output, as it was printed"),
    ("extensions", "frozen copies: loaded again from source"),
    ("lsp", "`theseus lsp setup` writes it again"),
    ("mcp", "what the MCP servers said, line by line"),
    ("self", "build trees, gates and locks"),
    ("theseus.sock", "a socket"),
    // Secrets, and caches of them: filled again from where they came, and one more place to lose them from. What was
    // read from the vault and a provider's sessions are in memory alone today; should one get a file, it goes here.
    // The private half of this server's own key pair, wherever it lies: a restored machine makes a pair of its own.
    ("identity", "never backed up: a new machine is a new one"),
    ("secrets", "the keys given to `theseus init`"),
    ("op-token", "the vault's own token"),
    ("owner-proof", "the authenticator's key"),
    ("mcp-server-key", "whoever reads it is a client"),
    ("hosts", "the work hosts' keys, in an agent"),
    ("signing", "the signing keys, unlocked"),
    ("crash", "a panic's words can quote a secret"),
    ("crashes", "a panic's words can quote a secret"),
];

/// What stands where a value was. The loader refuses it as a reference and prints it: a start says what is missing.
pub const LEFT_OUT: &str = "left out of the copy: fill this in";
/// What a restored file is called beside one that was there; it is not copied again.
const BESIDE: &str = ".from-s3-";
/// What has its place outside the state folder, in the copy and in the folder a restore writes.
const ELSEWHERE: &str = "elsewhere";
const GONE: &str = "it is not there";
/// A longer file is not one a person wrote.
const MAX_BYTES: u64 = 4 << 20;

/// A file of a set; and, by its key, a set in its row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Its path under the state folder; `elsewhere/<its path>` for one outside it.
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}

/// Who hears why the settings stay as they are, or that they went.
pub type Stay = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// The settings as they are now, when they could not go: the line that says so, of what is not in the copy.
pub fn stay(not_in: &[String]) -> Option<&String> {
    let of = |n: &&String| {
        let (name, _) = n.split_once(" (").unwrap_or_default();
        name == SETTINGS || name == crate::config_copy::FILE
    };
    not_in.iter().find(of)
}

/// The files that belonged together at one moment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Set {
    pub at_unix_ms: u64,
    /// The bucket and prefix it is under.
    pub to: String,
    pub files: Vec<Kept>,
    /// What is not in it, a line each: a setting whose value was left out, or a file, and why.
    pub not_in: Vec<String>,
}

/// The personas as they are now; none once the core is gone.
pub type Personas = Box<dyn Fn() -> Option<Arc<Book>> + Send + Sync>;

/// The files the daemon's settings name, and what may not leave.
pub struct Settings {
    cfg: Arc<Config>,
    personas: Personas,
    secrets: Vec<PathBuf>,
    board: Arc<SecretBoard>,
}

type Files = Vec<(String, PathBuf)>;
type Texts = BTreeMap<String, String>;

impl Settings {
    pub fn of(cfg: Arc<Config>, personas: Personas, board: Arc<SecretBoard>) -> Self {
        let mut secrets = crate::toolrun::secret_floor(&cfg);
        let files = cfg.secrets.values().filter_map(|r| r.strip_prefix("file:"));
        secrets.extend(files.map(expand));
        Self {
            cfg,
            personas,
            secrets,
            board,
        }
    }

    /// Where the files are: [`GO`], and what lies outside of it, by its own path. The book of personas changes while
    /// Theseus works, so it is asked each time, as the floor asks it.
    fn roots(&self) -> Option<Files> {
        let (cfg, state) = (&self.cfg, self.cfg.state_dir());
        let mut roots: Files = Vec::new();
        for n in GO {
            let path = match *n {
                SETTINGS => cfg.config_file.clone(),
                crate::config_copy::FILE => cfg.config_copy.clone(),
                BINDINGS => Some(cfg.discord.bindings_path(&state)),
                n => Some(state.join(n)),
            };
            roots.extend(path.map(|p| (n.to_string(), p)));
        }
        for f in cfg.context_paths(&*(self.personas)()?, None, true) {
            let p = theseus_tools::paths::normalize(&expand(&f.path));
            if !roots.iter().any(|(_, r)| p.starts_with(r)) {
                roots.push((format!("{ELSEWHERE}{}", p.display()), p));
            }
        }
        Some(roots)
    }

    /// Every file under `path`, in order. Hidden entries and links to folders are not followed. What is not there, or a
    /// folder that cannot be read, stands for itself: [`Self::gather`] says so.
    fn walk(name: &str, path: &Path, out: &mut Files) {
        let entries = (path.is_dir() && !name.starts_with(ELSEWHERE)).then(|| fs::read_dir(path));
        let Some(Ok(entries)) = entries else {
            return out.push((name.to_string(), path.to_path_buf()));
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let (n, p) = (e.file_name().to_string_lossy().into_owned(), e.path());
            let aside = n.starts_with('.') || n.contains(BESIDE);
            if !aside && !(p.is_symlink() && p.is_dir()) {
                Self::walk(&format!("{name}/{n}"), &p, out);
            }
        }
    }

    /// The files there are, and what tells that none changed without reading one. A secret that came to be known counts
    /// as a change: it may stand in a file.
    fn look(&self) -> Option<(Files, u64)> {
        let (mut files, mut h) = (Vec::new(), std::hash::DefaultHasher::new());
        for (name, path) in &self.roots()? {
            Self::walk(name, path, &mut files);
        }
        self.board.ready_names().hash(&mut h);
        for (name, path) in &files {
            let m = fs::metadata(path).ok();
            let m = m.map(|m| (m.len(), m.mtime(), m.mtime_nsec(), m.ino()));
            (name, m).hash(&mut h);
        }
        Some((files, h.finish()))
    }

    /// A file as it goes, or why it does not.
    fn read(&self, name: &str, path: &Path) -> Result<(String, Vec<String>), String> {
        if path.symlink_metadata().is_err() {
            return Err(GONE.into());
        }
        let real = fs::canonicalize(path).map_err(|_| "it cannot be read".to_string())?;
        for p in [path, &real] {
            let named = p.file_name().unwrap_or_default().to_string_lossy();
            if looks_like_a_secret(&named) || self.secrets.iter().any(|s| p.starts_with(s)) {
                return Err("it is a secret, or named like one".into());
            }
        }
        if fs::metadata(&real).is_ok_and(|m| m.len() > MAX_BYTES) {
            return Err("it is longer than 4 MiB".into());
        }
        let bytes = fs::read(&real).map_err(|_| "it cannot be read".to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| "it is not text".to_string())?;
        let scrubber = Scrubber::from_board(self.board.clone());
        fit(text, name.ends_with(".toml"), &scrubber)
    }

    /// The set as it is now, and the texts by digest. A file that cannot go as it is now stays as `last` had it.
    fn gather(&self, files: &Files, last: &Set) -> (Set, Texts) {
        let (mut set, mut texts) = (Set::default(), BTreeMap::new());
        set.to.clone_from(&last.to);
        for (name, path) in files {
            match self.read(name, path) {
                Ok((text, left_out)) => {
                    let sha256 = hex::encode(s3::sha256(text.as_bytes()));
                    let left = left_out.iter();
                    set.not_in.extend(left.map(|k| format!("{k} in {name}")));
                    set.files.push(Kept {
                        name: name.clone(),
                        sha256: sha256.clone(),
                        bytes: text.len() as u64,
                    });
                    texts.insert(sha256, text);
                }
                Err(why) => {
                    // A folder's name stands for all that was in it.
                    let inside = |n: &str| n.strip_prefix(name).is_some_and(|r| r.starts_with('/'));
                    let before = last
                        .files
                        .iter()
                        .filter(|f| f.name == *name || inside(&f.name));
                    let before: Vec<Kept> = before.cloned().collect();
                    let missed = name.starts_with(ELSEWHERE) || name == SETTINGS;
                    // Nobody has to have a file of [`GO`]; one that the settings or a persona name is missed.
                    if why == GONE && before.is_empty() && !missed {
                        continue;
                    }
                    let stands = match before.is_empty() {
                        true => "",
                        false => "; the copy before it stands",
                    };
                    set.not_in.push(format!("{name} ({why}{stands})"));
                    set.files.extend(before);
                }
            }
        }
        (set, texts)
    }
}

/// A text with no secret's value in it, and where one was: by the setting's name, or the line.
pub(crate) fn fit(
    mut text: String,
    toml: bool,
    scrubber: &Scrubber,
) -> Result<(String, Vec<String>), String> {
    let (mut left, mut taken) = (Vec::new(), Vec::new());
    if toml {
        for (key, value) in held(&text, scrubber)? {
            for q in ['"', '\''] {
                text = text.replace(&format!("{q}{value}{q}"), &format!("{q}{LEFT_OUT}{q}"));
            }
            left.push(key);
            taken.push(value);
        }
        let still: Vec<String> = held(&text, scrubber)?.into_iter().map(|h| h.0).collect();
        if !still.is_empty() {
            let still = still.join(", ");
            return Err(format!(
                "it holds a secret's value that could not be taken out: {still}"
            ));
        }
        let (settings, known) = (text.parse::<toml::Table>(), left.len());
        text = comments(&text, &taken, scrubber, &mut left);
        // A `#` in a text of many lines reads as a comment: what it takes along is the text's.
        if text.parse::<toml::Table>() != settings {
            let at = left[known..].join(" ");
            let at = at.trim_end_matches(',');
            return Err(format!(
                "it holds what may be a key and could not be taken out alone: {at}"
            ));
        }
    }
    // A comment, or a page in words: only what begins as a known kind of key does.
    let mut keys: Vec<String> = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            return Err(format!("it holds a private key, line {}", i + 1));
        }
        for w in words(line).filter(|w| known_start(w)) {
            keys.push(w.into());
            left.push(format!("line {}", i + 1));
        }
    }
    let text = keys.iter().fold(text, |t, w| t.replace(w, LEFT_OUT));
    let (text, known) = scrubber.scrub(&text);
    if known > 0 {
        left.push(format!("{known} value(s) Theseus knows as secrets"));
    }
    Ok((text, left))
}

/// The settings with every comment judged: one that is a setting commented out as it would be if it stood, under its
/// table, by its name; any other, and a remark behind a setting, as the words of a command, or for a value that was just
/// `taken` out. What holds a key goes without its words. The template's own words are public.
fn comments(text: &str, taken: &[String], scrubber: &Scrubber, left: &mut Vec<String>) -> String {
    let (names, mut table, mut out) = (named(text), String::new(), Vec::new());
    let remark = |line| {
        let (before, said): (&str, &str) = remark(line)?;
        let said = said.trim_matches([' ', '\t', '#', '\r']);
        (!said.is_empty() && !Config::EXAMPLE_TOML.contains(said)).then_some((before, said))
    };
    // One after the other, as they stand: a command may be commented out over many lines.
    let all = text.split('\n').map(|l| remark(l).map_or("", |r| r.1));
    let all: Vec<toml::Value> = all.map(|r| r.into()).collect();
    let keys = given(&all, true);
    for (i, line) in text.split('\n').enumerate() {
        let bare = line.trim_start_matches([' ', '\t', '#']);
        if bare.starts_with('[') && !bare.contains('=') {
            table = bare.into();
        }
        let Some((before, said)) = remark(line) else {
            out.push(line.to_string());
            continue;
        };
        let alone = before.trim().is_empty();
        let set = alone.then(|| commented(&table, said, &names, scrubber));
        let set = set.flatten();
        if set.is_none()
            && !keys.iter().any(|k| k == said)
            && !taken.iter().any(|v| said.contains(v))
        {
            out.push(line.to_string());
            continue;
        }
        // The name may be the key itself.
        let name = set.filter(|k| !a_key(k) && !known_start(k));
        let name = name.map_or("a remark".into(), |k| format!("{k} in a comment"));
        left.push(format!("{name}, line {},", i + 1));
        out.push(format!("{before}# {LEFT_OUT}"));
    }
    out.join("\n")
}

/// A line in what stands before its comment and the comment: the first `#` in no text.
fn remark(line: &str) -> Option<(&str, &str)> {
    let (mut quote, mut escaped) = (None, false);
    for (i, c) in line.char_indices() {
        match quote {
            _ if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            None if c == '#' => return Some(line.split_at(i)),
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
    }
    None
}

/// The name of a setting commented out, when it holds a secret's value.
fn commented(table: &str, said: &str, names: &[String], scrubber: &Scrubber) -> Option<String> {
    let of_name = |c: char| c.is_alphanumeric() || "_-.\" ".contains(c);
    let (k, v) = said.split_once('=')?;
    if k.trim().len() < 2 || !k.chars().all(of_name) {
        return None;
    }
    // As it is written; else its first word, as a text.
    let word = v.trim().trim_matches(['"', '\'']);
    let word = word.split(['"', '\'', ' ']).next().unwrap_or_default();
    let docs = [said.to_string(), format!("{k}= {word:?}")];
    let found = docs.iter().find_map(|d| {
        let doc = format!("{table}\n{d}").parse::<toml::Table>();
        let doc = doc.or_else(|_| d.parse()).ok()?;
        Some(found(&doc, names, scrubber))
    });
    found.filter(|f| !f.is_empty()).map(|_| k.trim().into())
}

/// The words a token could be: long, and with a digit.
fn words(line: &str) -> impl Iterator<Item = &str> {
    let apart = |c: char| c.is_whitespace() || "\"'`=,:;()<>[]{}*|".contains(c);
    line.split(apart)
        .filter(|w| w.len() >= 20 && w.bytes().any(|b| b.is_ascii_digit()))
}

/// Whether the shape of a known kind of key is there with a word's first character and not without it: `task-…` has `sk-`.
fn known_start(w: &str) -> bool {
    // plain cut: looked at, and not kept
    let (head, rest) = (w.get(..11), w.get(1..11));
    head.is_some_and(secret_shaped) && !rest.is_some_and(secret_shaped)
}

/// The settings of a document that hold a secret's value, each with its name. What is a secret is the program's own
/// knowledge: whatever under `[secrets]` is no reference, a key that names a secret and holds something else, an address
/// with a sign-in or a key in it, a key given to a command, a value the vault gave, and the shapes of keys.
pub(crate) fn held(text: &str, scrubber: &Scrubber) -> Result<Vec<(String, String)>, String> {
    let doc = text.parse::<toml::Table>();
    let doc = doc.map_err(|e| format!("it does not parse: {}", place_of(text, e)))?;
    Ok(found(&doc, &named(text), scrubber))
}

/// The names under `[secrets]`.
fn named(text: &str) -> Vec<String> {
    let doc: toml::Table = text.parse().unwrap_or_default();
    let secrets = doc.get("secrets").and_then(|s| s.as_table());
    secrets
        .into_iter()
        .flatten()
        .map(|(k, _)| k.clone())
        .collect()
}

fn found(doc: &toml::Table, names: &[String], scrubber: &Scrubber) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let last = |at: &str| at.rsplit('.').next().unwrap_or_default().to_string();
    let command = |at: &str| matches!(last(at).as_str(), "command" | "args" | "argv");
    let mut todo = vec![(String::new(), false, toml::Value::Table(doc.clone()))];
    while let Some((at, secret, v)) = todo.pop() {
        match v {
            toml::Value::Table(t) => {
                // A name its owner chose (`[mcp.servers.1password]`) says nothing of what is in the table.
                let path: Vec<String> = at.split('.').map(String::from).collect();
                let chosen = known::at(&path).is_some_and(|k| k.kind == known::Kind::Names);
                todo.extend(t.into_iter().map(|(k, v)| {
                    // `key` is a key's public name too (`[signing] key`, a persona's), and `[broker.secrets]` has postures.
                    let other =
                        k == "key" || k == "secrets" && !at.is_empty() || chosen && v.is_table();
                    let names_one = !other && key_reason(&k) == Some(SECRET_REASON);
                    let at = if at.is_empty() {
                        k
                    } else {
                        format!("{at}.{k}")
                    };
                    (at, secret || names_one, v)
                }))
            }
            toml::Value::Array(a) => {
                if command(&at) {
                    out.extend(given(&a, false).into_iter().map(|s| (at.clone(), s)));
                }
                todo.extend(a.into_iter().map(|v| (at.clone(), secret, v)));
            }
            toml::Value::Integer(n) if secret => out.push((at, n.to_string())),
            toml::Value::String(s) if s != LEFT_OUT && !s.is_empty() => {
                let address = !s.contains(' ') && address(&s);
                let line = command(&at) && !given(&[s.clone().into()], false).is_empty();
                // A host's pinned key is its public one.
                let judged = if s.contains(' ') { &s } else { past_host(&s) };
                let shaped = !at.ends_with("host_key") && words(judged).any(credential_shaped);
                let value = secret || address || line || shaped || looks_like_a_secret(&last(&at));
                if !refers(&s) && (value && !names.contains(&s) || scrubber.scrub(&s).1 > 0) {
                    out.push((at, s));
                }
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Of a command's words, those that hold a key: what follows a flag or a name that says so, in the same word or the next,
/// and what could be one. Where that is unclear it is taken for one: it is named, and a person can look. In a `remark`
/// most words are only words: what follows has a digit or is long, and a commit's id is none.
fn given(command: &[toml::Value], remark: bool) -> Vec<String> {
    let says = |n: &str| {
        let flag = n.starts_with('-');
        let n = n.trim_start_matches('-').to_lowercase().replace('-', "_");
        // A number of tokens, or what makes them.
        if n.contains("tokeniz") || n.starts_with("max_") && n.ends_with("_tokens") {
            return false;
        }
        let own = n.contains("authorization") || n == "key" || n.ends_with("_key");
        let flag = flag && matches!(n.as_str(), "pass" | "pwd" | "pat" | "auth");
        own || flag || looks_like_a_secret(&n)
    };
    // After `--auth` stands a way of signing in more often than a key.
    let way = |n: &str| n.trim_start_matches('-').eq_ignore_ascii_case("auth");
    let real = |v: &str, way: bool| {
        !(remark || way) || v.len() >= 16 || v.bytes().any(|b| b.is_ascii_digit())
    };
    let commit = |w: &str| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        remark && w.len() <= 40 && w.bytes().all(|b| b.is_ascii_hexdigit())
    };
    let (mut out, mut next, mut of_way) = (Vec::new(), false, false);
    let texts = command.iter().filter_map(|v| v.as_str());
    for s in texts.filter(|s| *s != LEFT_OUT) {
        let mut key = false;
        // JSON in a word is words too.
        let plain = s.replace("${", "$").replace(['"', '\'', '`'], "");
        let apart = |c: char| c.is_whitespace() || "{}[],".contains(c);
        for w in plain.split(apart).filter(|w| !w.is_empty()).map(unpinned) {
            let (name, rest) = w.split_once(['=', ':']).unwrap_or((w, ""));
            // A reference, or `$NAME`, is where a key is, and no key.
            let of_name = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
            let variable = |w: &str| w.strip_prefix('$').is_some_and(|n| n.bytes().all(of_name));
            let place = |w: &str| variable(w) || refers(w);
            let scheme = matches!(w.to_lowercase().as_str(), "bearer" | "basic");
            // After a flag for a key, `-x…` is the key and `--x` the next flag.
            let dash = w.starts_with('-') && !(next && w.len() > 3 && !w.starts_with("--"));
            let value = !dash && !place(w);
            key |= next && value && !scheme && real(w, of_way);
            let shell = !name.bytes().any(|b| b.is_ascii_lowercase());
            key |=
                says(name) && !rest.is_empty() && !place(rest) && (shell || real(rest, way(name)));
            key |= !place(w) && !place(rest) && (address(w) || address(rest));
            key |= value && !w.contains("://") && !w.contains("@sha256:") && a_key(w) && !commit(w);
            let flag = w.starts_with('-') && rest.is_empty() && says(name);
            let header = w.strip_suffix(':').and_then(|w| w.rsplit('=').next());
            of_way = flag && way(name) || of_way && scheme;
            next = flag || header.is_some_and(says) || next && scheme;
        }
        if key {
            out.push(s.to_string());
        }
    }
    out
}

/// Whether `s` says where a secret is.
fn refers(s: &str) -> bool {
    is_local(s) && check_local(s).is_ok() || SecretRef::parse(s).is_ok()
}

/// Whether an address has a sign-in, a query, or a key in what follows its host. A host's name is no secret: it goes in
/// the open wherever it is asked for.
fn address(s: &str) -> bool {
    let key = s.contains("://") && a_key(past_host(unpinned(s)));
    key || crate::config_change::show::credential_like(s)
}

/// What follows an address's host; what is no address, whole.
fn past_host(s: &str) -> &str {
    let Some((_, rest)) = s.split_once("://") else {
        return s;
    };
    rest.split_once('/').map_or("", |(_, path)| path)
}

/// A word without the commit a program is pinned to (`git+https://…@<40 hex digits>`).
fn unpinned(w: &str) -> &str {
    let commit = |c: &str| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit());
    let pinned = w.rsplit_once(['@', '#']);
    let pinned = pinned.filter(|(program, c)| program.contains('/') && commit(c));
    pinned.map_or(w, |(program, _)| program)
}

/// Whether a part of `s` could be a key: 32 hex digits or more, in groups or not; 16 letters and digits in one; or, cut
/// by `-` and `_` or not, 24 in both cases with a digit, or 32 without. With a plain word between the cuts it is a name.
fn a_key(s: &str) -> bool {
    let part = |c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_');
    s.split(part).any(|p| {
        let bare = p.replace(['-', '_'], "");
        let has = |r: &str, f: fn(&u8) -> bool| r.bytes().any(|b| f(&b));
        let digit = has(&bare, u8::is_ascii_digit);
        let plain = |r: &str| {
            r.len() >= 4
                && r.bytes().all(|b| b.is_ascii_alphabetic())
                && r.bytes().skip(1).all(|b| b.is_ascii_lowercase())
        };
        let cases = has(&bare, u8::is_ascii_uppercase) && has(&bare, u8::is_ascii_lowercase);
        let mixed = |r: &str| has(r, u8::is_ascii_digit) && has(r, u8::is_ascii_alphabetic);
        bare.len() >= 32 && bare.bytes().all(|b| b.is_ascii_hexdigit())
            || p.split(['-', '_']).any(|r| r.len() >= 16 && mixed(r))
            || cases
                && !p.split(['-', '_']).any(plain)
                && (bare.len() >= 32 || digit && bare.len() >= 24)
    })
}

impl Shipper {
    /// Send the settings when a file changed: what S3 has not, the set, and its row. A failure is the pass's.
    pub(super) async fn ship_settings(&mut self) -> Result<(), Halt> {
        let settings = self.hooks.settings.clone();
        let Some(settings) = settings.filter(|s| s.board.is_settled()) else {
            return Ok(());
        };
        let Some((files, stamp)) = blocking(|| settings.look()) else {
            return Ok(());
        };
        if self.settings_seen == Some(stamp) {
            return Ok(());
        }
        let to = format!("{}/{}", self.status.bucket, self.prefix);
        let (last, (mut set, texts)) = blocking(|| {
            let kept = fs::read(self.paths.state.join(LAST)).unwrap_or_default();
            let mut last: Set = serde_json::from_slice(&kept).unwrap_or_default();
            if last.to != to {
                (last, last.to) = (Set::default(), to);
            }
            let now = settings.gather(&files, &last);
            (last, now)
        });
        set.at_unix_ms = last.at_unix_ms;
        if last.at_unix_ms == 0 || (&last.files, &last.not_in) != (&set.files, &set.not_in) {
            set.at_unix_ms = now_unix_ms().max(last.at_unix_ms + 1);
            self.send_settings(&last, &set, &texts).await?;
        }
        self.status.settings_unix_ms = Some(set.at_unix_ms);
        self.status.settings_files = set.files.len() as u64;
        self.status.settings_left_out = set.not_in;
        self.settings_seen = Some(stamp);
        Ok(())
    }

    async fn send_settings(&mut self, last: &Set, set: &Set, texts: &Texts) -> Result<(), Halt> {
        for (sha, text) in texts {
            if !last.files.iter().any(|f| f.sha256 == *sha) {
                let key = format!("{}settings/files/{sha}", self.prefix);
                self.put_settings(&key, text.as_bytes()).await?;
            }
        }
        let (at, when) = (set.at_unix_ms, utc(set.at_unix_ms).replace([' ', ':'], "-"));
        let key = format!("{}settings/sets/{when}-{at}.json", self.prefix);
        let body = serde_json::to_vec_pretty(set).map_err(|e| Halt::Retry(e.to_string()))?;
        self.put_settings(&key, &body).await?;
        let attrs = [
            ("name", json!(key)),
            ("sha256", json!(hex::encode(s3::sha256(&body)))),
            ("bytes", json!(body.len())),
        ];
        let pk = format!("{}#settings", self.deployment);
        let row = rows::item(pk, format!("{at:015}"), &attrs);
        self.flush_rows(vec![row]).await?;
        blocking(|| cursor::write_whole(&self.paths, LAST, &body))
            .map_err(retry("saving the settings' set"))
    }

    async fn put_settings(&mut self, key: &str, bytes: &[u8]) -> Result<(), Halt> {
        let sha = s3::b64(&s3::sha256(bytes));
        let put = self.bucket.put(key, bytes, &sha).await;
        put.map_err(|e| Halt::Retry(format!("the settings: {e}")))?;
        self.shipped("settings", bytes.len() as u64);
        Ok(())
    }
}

/// The last set sent, beside the cursor.
const LAST: &str = "settings.json";

/// The settings of the newest set at or before `at`, written under `state`: never over a file that is
/// there, whose copy gets a name of its own beside it. The lines that say what went where, and what is the owner's to do.
pub async fn restore(reader: &Reader, deployment: &str, state: &Path, at: u64) -> Result<String> {
    let found = reader.query(&format!("{deployment}#settings")).await;
    let found = found.map_err(Error::msg)?;
    let time = |r: &super::read::Row| r.get("sk")?.as_str()?.parse::<u64>().ok();
    let Some(oldest) = found.first().and_then(time) else {
        return Ok("settings: none in this copy (an older build made it)\n".into());
    };
    let row = found.iter().rfind(|r| time(r).is_some_and(|t| t <= at));
    let row = row.with_context(|| format!("the oldest settings are of {}", utc(oldest)))?;
    let row: Kept = serde_json::from_value(json!(row))?;
    let sha = Digest::Hex(row.sha256);
    let body = reader.get(&row.name, row.bytes, &sha).await;
    let set: Set = serde_json::from_slice(&body.map_err(Error::msg)?)?;
    let (when, n, dir) = (utc(set.at_unix_ms), set.files.len(), state.display());
    let mut said = vec![format!("settings of {when}: {n} file(s), into {dir}")];
    let (mut missing, mut start, now) = (set.not_in, None, now_unix_ms());
    // Into a place that may be in use: what comes to life there is named, each file.
    let alone = at != u64::MAX;
    for f in set.files {
        let (name, sha) = (f.name, Digest::Hex(f.sha256.clone()));
        // A name of S3's never leads out of the state folder, nor to what is never in the copy.
        let inside = |c| matches!(c, Component::Normal(_));
        let first = name.split('/').next().unwrap_or_default();
        if !Path::new(&name).components().all(inside)
            || !(GO.contains(&first) || first == ELSEWHERE)
        {
            missing.push(format!("{name:?} (no name of the copy's)"));
            continue;
        }
        let key = format!("{}settings/files/{}", super::prefix(deployment), f.sha256);
        let bytes = match reader.get(&key, f.bytes, &sha).await {
            Ok(bytes) => bytes,
            Err(e) => {
                missing.push(format!("{name} ({e})"));
                continue;
            }
        };
        let to = blocking(|| place(state.join(&name), &bytes, now));
        let (to, new) = to.with_context(|| format!("writing {name}"))?;
        let at = to.display();
        if to != state.join(&name) {
            said.push(format!("  {name} was there and stays; the copy's is {at}"));
        } else if let Some(was) = name.strip_prefix(ELSEWHERE) {
            said.push(format!("  {at} was at {was}: yours to bring there"));
        } else if new && alone {
            said.push(format!("  {at} was not there, and is now"));
        }
        if name == SETTINGS {
            start = Some(format!("theseusd --config {at} --state-dir {dir}"));
            // A key in a file or a variable of the old machine is not in the copy.
            let doc: toml::Table = String::from_utf8_lossy(&bytes).parse()?;
            let keys = doc.get("secrets").and_then(|s| s.as_table());
            for (k, v) in keys.into_iter().flatten() {
                let from = v.as_str().filter(|r| is_local(r));
                missing.extend(from.map(|r| format!("the key secrets.{k}, read from {r}")));
            }
        }
    }
    let lacks = |m: &String| format!("  not in the copy, yours to fill in: {m}");
    said.extend(missing.iter().map(lacks));
    said.extend(start.map(|s| format!("  to start on them: {s}")));
    Ok(said.join("\n") + "\n")
}

/// Write `bytes` at `to`, or beside another file that stands there; and whether it wrote.
fn place(mut to: PathBuf, bytes: &[u8], now: u64) -> std::io::Result<(PathBuf, bool)> {
    if to.symlink_metadata().is_ok() {
        if fs::read(&to).is_ok_and(|b| b == bytes) {
            return Ok((to, false));
        }
        to.as_mut_os_string().push(format!("{BESIDE}{now}"));
    }
    fs::create_dir_all(to.parent().unwrap_or(&to))?;
    let mut new = fs::OpenOptions::new();
    let new = new.write(true).create_new(true).mode(0o600);
    new.open(&to)?.write_all(bytes)?;
    Ok((to, true))
}

/// The META mark that he was told his newest settings are not in the copy, until they are again.
const TOLD: &str = "aws.settings_stay";

/// What he is told then.
pub(crate) fn stay_text(line: &str) -> String {
    crate::owner_note::note(
        crate::owner_note::Kind::Action,
        "Your newest settings are not in the backup",
        &format!("{line}."),
        "If this machine were lost now, they would not come back as they are. Put that right in the file, and they go \
         within a minute; a key belongs in your vault. You hear of this once, until they are in again.",
    )
}

impl crate::Core {
    /// The tender looked: his settings are in the copy as they are, or `stay` says why not. Told once while it lasts.
    pub(crate) fn settings_stay(&self, stay: Option<&str>) {
        let told = self.store.get_meta::<bool>(TOLD).ok().flatten().is_some();
        if told == stay.is_some() {
            return;
        }
        let written = self.unless_closed(|| -> Result<()> {
            let Some(line) = stay else {
                return self.store.delete_meta(TOLD);
            };
            let text = self.tools.scrubber.scrub(&stay_text(line)).0;
            let (post, mut frame) = self
                .outbox
                .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
            let mark =
                theseus_store::NewRecord::json(theseus_store::kinds::META, Some(TOLD), &true)?;
            frame.push(mark);
            self.store.append(&frame)?;
            self.outbox.posted(&post);
            Ok(())
        });
        if let Some(Err(e)) = written {
            tracing::warn!(error = %format!("{e:#}"), "durability: the owner's notice was not written");
        }
    }
}

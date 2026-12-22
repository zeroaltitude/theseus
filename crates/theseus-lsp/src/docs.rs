//! Document sync: full text, one version per document.
//!
//! A document is opened with its whole text (`didOpen`, the next version even after a close), and each
//! change sends the whole text again with the next version (`didChange`).
//! The client remembers each open file's modification time and size, and
//! before every request about a document it checks them all
//! ([`Client::sync_disk`]): a file changed on disk is sent again, and one
//! that is gone is closed. So a request never reads a document older than
//! the file, whoever wrote it. After a write of its own (L3's `fs.write`,
//! `fs.edit`, `fs.patch`), a caller says so with [`Client::file_changed`],
//! which also tells the server's file watcher. For a server that checks
//! after a save (`Options::check_token`, rust-analyzer), it opens and saves a
//! file it has not opened, so the check covers that file's first edit too.
//!
//! **A held document** (issue 144) carries a text that is not its file's: another checkout's text of the same file,
//! laid over the served one for a question ([`Client::hold`]). The disk sync and the least-used close leave it alone
//! until [`Client::release`] gives it its file's text again, as a change, and leaves it open: a `didClose` makes
//! rust-analyzer drop the file until its loader reads it again, and a question asked in that moment is answered without
//! it (measured: 0 of 185 references). A held document with no file (one only the other checkout has) is emptied and
//! stays open and held, a tombstone no module names: its close would be a removed file, a change of the workspace's
//! shape, and a question asked then is answered without the files around it (measured too).
//!
//! **A server behind a view** ([`crate::broker::Hello::view`], issue 154: ty, TypeScript) sees files that are there and
//! files that are not, as the other checkout has them: a file only that checkout has is closed on release (the broker
//! takes it out of the view), and one it removed is said to be gone ([`Client::gone`]) and not emptied, since an emptied
//! module still shadows what took its place (`a.ts` for `a.tsx`: measured). Both servers answer right at once after either.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::json;

use crate::client::{Client, Error};
use crate::types::FileChangeType;
use crate::uri;

/// A `didSave`: the count of messages sent with it, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Saved {
    pub(crate) sent: u64,
    pub(crate) at: tokio::time::Instant,
}

/// An open document.
#[derive(Debug, Clone)]
pub(crate) struct Doc {
    pub(crate) path: PathBuf,
    pub(crate) version: i32,
    pub(crate) text: String,
    /// The file's modification time and size when it was last read.
    stamp: Option<(SystemTime, u64)>,
    /// The count of messages sent when this version went out.
    pub(crate) sent_at: u64,
    /// The `didSave` of this version; the next change clears it.
    pub(crate) saved: Option<Saved>,
    /// When a request or a change last named it, on the client's own count
    /// ([`crate::Options::max_open_docs`]'s least recently used close).
    pub(crate) used: u64,
    /// Held: its text is another checkout's, until released.
    pub(crate) held: bool,
    /// A held document whose file was not there when it was released, emptied (a tombstone): the disk sync gives it
    /// its file's text, and lets it go, once the file is there (one the served checkout gains later, say).
    pub(crate) tomb: bool,
}

/// The language id LSP names a file's language by, from its extension.
pub fn language_id(path: &Path) -> &'static str {
    // A few files are known by their whole name.
    match path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
    {
        "Dockerfile" | "Containerfile" => return "dockerfile",
        "Makefile" | "makefile" | "GNUmakefile" => return "makefile",
        "CMakeLists.txt" => return "cmake",
        _ => {}
    }
    // The LSP specification's identifiers (3.17, "Text Document Item"), and
    // kotlin, jsonc and zig, which their servers expect.
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "py" | "pyi" => "python",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "rs" => "rust",
        "json" => "json",
        "jsonc" => "jsonc",
        "toml" => "toml",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" | "ipp" => "cpp",
        "m" => "objective-c",
        "mm" => "objective-cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "scala" | "sc" => "scala",
        "groovy" | "gradle" => "groovy",
        "clj" | "cljs" | "cljc" | "edn" => "clojure",
        "rb" => "ruby",
        "php" => "php",
        "pl" | "pm" => "perl",
        "raku" | "p6" => "perl6",
        "swift" => "swift",
        "lua" => "lua",
        "r" | "R" => "r",
        "dart" => "dart",
        "ex" | "exs" => "elixir",
        "erl" | "hrl" => "erlang",
        "hs" => "haskell",
        "fs" | "fsi" | "fsx" => "fsharp",
        "vb" => "vb",
        "zig" => "zig",
        "d" => "d",
        "sh" | "bash" | "zsh" | "ksh" => "shellscript",
        "ps1" | "psm1" => "powershell",
        "bat" | "cmd" => "bat",
        "sql" => "sql",
        "yaml" | "yml" => "yaml",
        "xml" | "xsd" => "xml",
        "xsl" | "xslt" => "xsl",
        "md" | "markdown" => "markdown",
        "tex" => "latex",
        "bib" => "bibtex",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sass" => "sass",
        "less" => "less",
        "hbs" | "handlebars" => "handlebars",
        "pug" | "jade" => "jade",
        "cshtml" => "razor",
        "coffee" => "coffeescript",
        "ini" => "ini",
        "diff" | "patch" => "diff",
        "mk" => "makefile",
        "dockerfile" => "dockerfile",
        _ => "plaintext",
    }
}

/// A file's text and stamp, read now. `Ok(None)`: it does not exist.
async fn read(path: &Path) -> Result<Option<(String, (SystemTime, u64))>, Error> {
    let err = |e: std::io::Error| Error::File {
        path: path.to_path_buf(),
        message: e.to_string(),
    };
    let meta = match tokio::fs::metadata(path).await {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(err(e)),
    };
    let text = tokio::fs::read_to_string(path).await.map_err(err)?;
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    Ok(Some((text, (mtime, meta.len()))))
}

async fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = tokio::fs::metadata(path).await.ok()?;
    Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
}

impl Client {
    /// The document's URI (normalized), or an error for a relative path.
    pub fn uri(&self, path: &Path) -> Result<String, Error> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.shared().opts.root.join(path)
        };
        uri::from_path(&abs).ok_or_else(|| Error::File {
            path: path.to_path_buf(),
            message: "not a path a file URI can name".into(),
        })
    }

    fn abs(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.shared().opts.root.join(path)
        }
    }

    /// Open a file from disk, or, if it is open, bring it up to date with
    /// the disk. Returns its version.
    pub async fn open(&self, path: &Path) -> Result<i32, Error> {
        let _sync = self.shared().sync.lock().await;
        self.open_locked(path).await
    }

    async fn open_locked(&self, path: &Path) -> Result<i32, Error> {
        let path = self.abs(path);
        let uri = self.uri(&path)?;
        if self.shared().lock().docs.contains_key(&uri) {
            self.resync_locked(&uri).await?;
            self.touch(&uri);
            return self.version(&uri).ok_or_else(|| Error::File {
                path: path.clone(),
                message: "the file is gone".into(),
            });
        }
        let Some((text, stamp)) = read(&path).await? else {
            return Err(Error::File {
                path,
                message: "no such file".into(),
            });
        };
        let version = self
            .shared()
            .lock()
            .closed_versions
            .get(&uri)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| Error::File {
                path: path.clone(),
                message: "document version exhausted".into(),
            })?;
        let params = json!({ "textDocument": {
            "uri": uri, "languageId": language_id(&path), "version": version, "text": text,
        }});
        let s = self.shared();
        s.send_open(
            uri.clone(),
            Doc {
                path,
                version,
                text,
                stamp: Some(stamp),
                sent_at: 0,
                saved: None,
                used: 0,
                held: false,
                tomb: false,
            },
            crate::jsonrpc::notification("textDocument/didOpen", params),
        );
        self.touch(&uri);
        self.close_least_used(&uri);
        Ok(version)
    }

    /// The document was named now: the last to be closed.
    fn touch(&self, uri: &str) {
        let mut st = self.shared().lock();
        st.uses += 1;
        let n = st.uses;
        if let Some(d) = st.docs.get_mut(uri) {
            d.used = n;
        }
    }

    /// Past [`crate::Options::max_open_docs`], `didClose` the least recently used
    /// documents but `keep` (the audit's §2.3: open documents only grew, and
    /// every request stats each of them, and the server holds them all).
    fn close_least_used(&self, keep: &str) {
        let max = self.shared().opts.max_open_docs.max(1);
        loop {
            let victim = {
                let st = self.shared().lock();
                if st.docs.len() <= max {
                    return;
                }
                st.docs
                    .iter()
                    .filter(|(u, d)| u.as_str() != keep && !d.held)
                    .min_by_key(|(_, d)| d.used)
                    .map(|(u, _)| u.clone())
            };
            let Some(uri) = victim else { return };
            self.close_uri(&uri);
        }
    }

    fn version(&self, uri: &str) -> Option<i32> {
        self.shared().lock().docs.get(uri).map(|d| d.version)
    }

    /// Whether the file is open, and at which version.
    pub fn open_version(&self, path: &Path) -> Option<i32> {
        self.version(&self.uri(path).ok()?)
    }

    /// Send new text for a document, opening it first if it is not open.
    /// Returns the new version.
    pub async fn change(&self, path: &Path, text: String) -> Result<i32, Error> {
        let _sync = self.shared().sync.lock().await;
        let uri = self.uri(path)?;
        if !self.shared().lock().docs.contains_key(&uri) {
            self.open_locked(path).await?;
        }
        Ok(self.send_change(&uri, text, None))
    }

    /// `didChange` with the whole text, and the next version.
    fn send_change(&self, uri: &str, text: String, stamp: Option<(SystemTime, u64)>) -> i32 {
        let s = self.shared();
        let mut st = s.lock();
        let Some(doc) = st.docs.get_mut(uri) else {
            return 0;
        };
        doc.version += 1;
        let version = doc.version;
        let params = json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [{ "text": text }],
        });
        doc.text = text;
        doc.saved = None;
        if stamp.is_some() {
            doc.stamp = stamp;
        }
        drop(st);
        let sent = s.send(crate::jsonrpc::notification(
            "textDocument/didChange",
            params,
        ));
        if let Some(doc) = s.lock().docs.get_mut(uri) {
            doc.sent_at = sent;
        }
        version
    }

    /// `didSave`, with the text when the server asked for it. The save is
    /// kept with the document's version, for the wait on its check.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let uri = self.uri(path)?;
        let s = self.shared();
        let st = s.lock();
        let Some(doc) = st.docs.get(&uri) else {
            return Ok(());
        };
        let version = doc.version;
        let mut params = json!({ "textDocument": { "uri": uri } });
        if st.caps.save_include_text {
            params["text"] = json!(doc.text);
        }
        drop(st);
        let sent = s.send(crate::jsonrpc::notification("textDocument/didSave", params));
        let saved = Saved {
            sent,
            at: tokio::time::Instant::now(),
        };
        let mut st = s.lock();
        st.last_save = Some(saved);
        if let Some(d) = st.docs.get_mut(&uri).filter(|d| d.version == version) {
            d.saved = Some(saved);
        }
        Ok(())
    }

    /// Lay `text` over the document at `path` (issue 144): opened with it, or changed to it, and held so, whatever its
    /// file says, until [`Client::release`]. Returns its version.
    pub async fn hold(&self, path: &Path, text: String) -> Result<i32, Error> {
        let _sync = self.shared().sync.lock().await;
        let path = self.abs(path);
        let uri = self.uri(&path)?;
        if self.shared().lock().gone.remove(&uri) {
            self.said_gone(&uri, false);
        }
        let open = self.shared().lock().docs.get(&uri).map(|d| d.text == text);
        let version = match open {
            Some(true) => self.version(&uri).unwrap_or(0),
            Some(false) => self.send_change(&uri, text, None),
            None => {
                let version = self
                    .shared()
                    .lock()
                    .closed_versions
                    .get(&uri)
                    .copied()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(|| Error::File {
                        path: path.clone(),
                        message: "document version exhausted".into(),
                    })?;
                let params = json!({ "textDocument": {
                    "uri": uri, "languageId": language_id(&path), "version": version, "text": text,
                }});
                let doc = Doc {
                    path,
                    version,
                    text,
                    stamp: None,
                    sent_at: 0,
                    saved: None,
                    used: 0,
                    held: true,
                    tomb: false,
                };
                self.shared().send_open(
                    uri.clone(),
                    doc,
                    crate::jsonrpc::notification("textDocument/didOpen", params),
                );
                version
            }
        };
        {
            let mut st = self.shared().lock();
            // What was said of another text of it is no answer for this one (review r1, B4).
            st.pushed.remove(&uri);
            st.pulled.remove(&uri);
            if let Some(d) = st.docs.get_mut(&uri) {
                d.held = true;
                d.tomb = false;
            }
        }
        self.touch(&uri);
        Ok(version)
    }

    /// The held document at `path` back on its file: changed to the file's text and left open, no longer held; or, for
    /// a file that is not there, emptied and left open and held (the module's tombstone). A document not held is left
    /// alone.
    pub async fn release(&self, path: &Path) -> Result<(), Error> {
        let _sync = self.shared().sync.lock().await;
        let path = self.abs(path);
        let uri = self.uri(&path)?;
        if self.shared().lock().gone.remove(&uri) {
            self.said_gone(&uri, false);
            return Ok(());
        }
        let held = self.shared().lock().docs.get(&uri).is_some_and(|d| d.held);
        if !held {
            return Ok(());
        }
        {
            let mut st = self.shared().lock();
            st.pushed.remove(&uri);
            st.pulled.remove(&uri);
        }
        match read(&path).await {
            Ok(Some((text, stamp))) => {
                let same = self
                    .shared()
                    .lock()
                    .docs
                    .get(&uri)
                    .is_some_and(|d| d.text == text);
                if !same {
                    self.send_change(&uri, text, Some(stamp));
                }
                if let Some(d) = self.shared().lock().docs.get_mut(&uri) {
                    d.held = false;
                    d.tomb = false;
                    d.stamp = Some(stamp);
                }
            }
            // Not there, behind a view: closed, and the broker takes it out of the view.
            _ if self.has_view() => self.close_uri(&uri),
            // Not there (or unreadable): nothing of its text may stay in the server, and no close either.
            _ => {
                let empty = self
                    .shared()
                    .lock()
                    .docs
                    .get(&uri)
                    .is_some_and(|d| d.text.is_empty());
                if !empty {
                    self.send_change(&uri, String::new(), None);
                }
                if let Some(d) = self.shared().lock().docs.get_mut(&uri) {
                    d.tomb = true;
                }
            }
        }
        Ok(())
    }

    /// The file at `path` is not in the checkout asked about: closed, and out of the server's view until
    /// [`Client::release`]. Only for a server behind a view.
    pub async fn gone(&self, path: &Path) -> Result<(), Error> {
        if !self.has_view() {
            return Err(Error::NotOffered("a view of its files".into()));
        }
        let _sync = self.shared().sync.lock().await;
        let uri = self.uri(&self.abs(path))?;
        self.close_uri(&uri);
        if self.shared().lock().gone.insert(uri.clone()) {
            self.said_gone(&uri, true);
        }
        Ok(())
    }

    fn said_gone(&self, uri: &str, gone: bool) {
        self.notify(crate::broker::GONE, json!({ "uri": uri, "gone": gone }));
    }

    /// Whether the server reads a view of the root ([`crate::broker::Hello::view`]).
    pub fn has_view(&self) -> bool {
        self.shared().lock().broker.as_ref().is_some_and(|b| b.view)
    }

    /// Whether the document at `path` is held: another checkout's text of it, or gone as that checkout has it.
    pub fn is_held(&self, path: &Path) -> bool {
        self.uri(path).ok().is_some_and(|u| {
            let st = self.shared().lock();
            st.gone.contains(&u) || st.docs.get(&u).is_some_and(|d| d.held)
        })
    }

    /// `didClose`, and forget the document.
    pub fn close(&self, path: &Path) -> Result<(), Error> {
        let uri = self.uri(path)?;
        self.close_uri(&uri);
        Ok(())
    }

    fn close_uri(&self, uri: &str) {
        let s = self.shared();
        let was_open = {
            let mut st = s.lock();
            st.pushed.remove(uri);
            st.pulled.remove(uri);
            match st.docs.remove(uri) {
                Some(doc) => {
                    st.closed_versions.insert(uri.to_string(), doc.version);
                    true
                }
                None => false,
            }
        };
        if was_open {
            s.send(crate::jsonrpc::notification(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            ));
        }
    }

    /// `workspace/didChangeWatchedFiles`.
    pub fn watched_files_changed(
        &self,
        changes: &[(PathBuf, FileChangeType)],
    ) -> Result<(), Error> {
        let mut list = Vec::new();
        for (p, t) in changes {
            list.push(json!({ "uri": self.uri(p)?, "type": t }));
        }
        if !list.is_empty() {
            self.notify(
                "workspace/didChangeWatchedFiles",
                json!({ "changes": list }),
            );
        }
        Ok(())
    }

    /// A file was written (or removed) outside the server's sight: an open
    /// document is sent again and saved, a removed one closed, and the file
    /// watcher is told either way. For a server that checks after a save,
    /// a file not open is opened and saved, so its first edit is checked too.
    pub async fn file_changed(&self, path: &Path) -> Result<(), Error> {
        let _sync = self.shared().sync.lock().await;
        let path = self.abs(path);
        let uri = self.uri(&path)?;
        let open = self.shared().lock().docs.contains_key(&uri);
        let exists = stamp(&path).await.is_some();
        let kind = match (open, exists) {
            (_, false) => FileChangeType::Deleted,
            (true, true) => FileChangeType::Changed,
            (false, true) => FileChangeType::Created,
        };
        if open {
            self.resync_locked(&uri).await?;
            if exists {
                self.save(&path)?;
            }
        } else if exists && self.shared().check_token().is_some() {
            self.open_locked(&path).await?;
            self.save(&path)?;
        }
        // A file this client has not seen may still be new to the server:
        // `Created` and `Changed` are both "read it again".
        self.watched_files_changed(&[(path, kind)])
    }

    /// Send again every open document whose file changed on disk (its
    /// modification time or size), and close any whose file is gone.
    /// Returns how many it sent or closed.
    pub async fn sync_disk(&self) -> Result<usize, Error> {
        let _sync = self.shared().sync.lock().await;
        let uris: Vec<String> = self.shared().lock().docs.keys().cloned().collect();
        let mut n = 0;
        for uri in uris {
            if self.resync_locked(&uri).await? {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Bring one open document up to date with its file. Holds the sync
    /// lock (its caller does).
    async fn resync_locked(&self, uri: &str) -> Result<bool, Error> {
        let Some((path, old, tomb)) = self
            .shared()
            .lock()
            .docs
            .get(uri)
            .filter(|d| !d.held || d.tomb)
            .map(|d| (d.path.clone(), d.stamp, d.tomb))
        else {
            return Ok(false);
        };
        // A tombstone stays empty while its file is not there, and is its file's from the moment it is (review r1, B3).
        if tomb {
            let Some((text, stamp)) = read(&path).await? else {
                return Ok(false);
            };
            {
                let mut st = self.shared().lock();
                st.pushed.remove(uri);
                st.pulled.remove(uri);
            }
            self.send_change(uri, text, Some(stamp));
            if let Some(d) = self.shared().lock().docs.get_mut(uri) {
                d.held = false;
                d.tomb = false;
            }
            return Ok(true);
        }
        let now = stamp(&path).await;
        if now.is_some() && now == old {
            return Ok(false);
        }
        match read(&path).await? {
            None => {
                self.close_uri(uri);
                Ok(true)
            }
            Some((text, stamp)) => {
                let same = self
                    .shared()
                    .lock()
                    .docs
                    .get(uri)
                    .is_some_and(|d| d.text == text);
                if same {
                    if let Some(d) = self.shared().lock().docs.get_mut(uri) {
                        d.stamp = Some(stamp);
                    }
                    return Ok(false);
                }
                self.send_change(uri, text, Some(stamp));
                Ok(true)
            }
        }
    }

    /// Open the file if it is not open, and sync every open document with
    /// the disk: what a request about a document does first. Returns the
    /// document's URI.
    pub(crate) async fn prepare(&self, path: &Path) -> Result<String, Error> {
        let uri = self.uri(path)?;
        self.sync_disk().await?;
        if !self.shared().lock().docs.contains_key(&uri) {
            self.open(path).await?;
        }
        self.touch(&uri);
        Ok(uri)
    }
}

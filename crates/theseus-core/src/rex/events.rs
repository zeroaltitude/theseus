//! What the watch reads from `rex events --all --json` (issue 83): one JSON object a line, of which
//! four kinds matter. Everything else (clients joining, windows, sizes, a process's name) is
//! passed over.
//!
//! - `session_event` / `block_event` `program_status_changed`: a program in a pane reported its
//!   state (OSC 7501). `blocked` is the one the watch tells; any other state of the same record
//!   (`working`, `idle`, `done`, ...) ends a blocked one.
//! - `session_event` / `block_event` `program_status_removed`: records gone (`clear`, or Rex's own
//!   `child_exited` when the program ended).
//! - `session_event` `block_closed`: the pane closed.
//! - `session_destroyed`: the session ended, with every pane in it.

use serde_json::Value;

/// One status record a program reported, as Rex keeps it (`program_status`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// The record's id: a program may keep several; most use the empty one.
    pub id: String,
    /// `blocked`, `working`, `idle`, `done`, `error`, ...
    pub state: String,
    /// What blocks it (`permission`, `question`, ...), when it says.
    pub kind: String,
    /// The program that reported it, by its own name.
    pub app: String,
    /// Its one-line message, in its own words: outside text.
    pub msg: String,
    /// When Rex took the report: the same report seen twice has the same time.
    pub at: String,
}

impl Record {
    /// A record as Rex writes it, in an event (`record`, with the id beside it) or a listing.
    pub fn of(v: &Value) -> Option<Self> {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let state = text("state");
        if state.is_empty() {
            return None;
        }
        let app = match text("effective_app") {
            a if a.is_empty() => text("app"),
            a => a,
        };
        Some(Self {
            id: text("id"),
            state,
            kind: text("kind"),
            app,
            msg: text("msg"),
            at: text("updated_at"),
        })
    }

    pub fn blocked(&self) -> bool {
        self.state == "blocked"
    }
}

/// What one event line says, for the watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// The record `record.id` of the pane `block` in `session` is now `record`.
    Status {
        session: String,
        block: String,
        record: Record,
    },
    /// These records of the pane `block` are gone, and why (`clear`, `child_exited`).
    Removed {
        block: String,
        ids: Vec<String>,
        reason: String,
    },
    /// The pane `block` closed.
    BlockClosed { block: String },
    /// The session `session` ended, with its panes.
    SessionGone { session: String },
}

/// One line of `rex events --all --json`, or none when it is nothing the watch reads.
pub fn parse(line: &str) -> Option<Seen> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = |v: &Value| v.as_str().map(str::to_string);
    match v["type"].as_str()? {
        "session_destroyed" => Some(Seen::SessionGone {
            session: text(&v["payload"]["session_id"])?,
        }),
        "session_event" => {
            let session = text(&v["payload"]["session_id"])?;
            let e = &v["payload"]["event"];
            let p = &e["payload"];
            match e["type"].as_str()? {
                "block_closed" => Some(Seen::BlockClosed {
                    block: text(&p["block_id"])?,
                }),
                "block_event" => {
                    let block = text(&p["block_id"])?;
                    let body = &p["payload"];
                    match p["name"].as_str()? {
                        "program_status_changed" => {
                            let mut r = body["record"].clone();
                            r["id"] = body["id"].clone();
                            Some(Seen::Status {
                                session,
                                block,
                                record: Record::of(&r)?,
                            })
                        }
                        "program_status_removed" => Some(Seen::Removed {
                            block,
                            ids: body["ids"]
                                .as_array()?
                                .iter()
                                .filter_map(|i| i.as_str().map(str::to_string))
                                .collect(),
                            reason: text(&body["reason"]).unwrap_or_default(),
                        }),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

//! `theseus import` (theseus-0lrr.6): the operator's past history, from an
//! outside pipeline's episode files, into imported sessions.
//!
//! - `import openclaw <file>...` streams each file a batch at a time
//!   (`BATCH_LINES` lines or `BATCH_BYTES`, whichever comes first) through
//!   `import.episodes`, one batch in flight, with a short pause between
//!   batches, so a file of hundreds of megabytes is never read whole and the
//!   daemon answers others meanwhile. Each file's counts go to stdout, and
//!   each rejected line with its number.
//! - `import erase --tag <tag>` tombstones a tag's every session and node,
//!   and takes back the topics' memberships and the topics nothing uses.
//! - `import topics --tag <tag>` makes a tag's sessions' topic labels the
//!   ontology's topics and memberships (theseus-anh3): run once after an
//!   import; a second run changes nothing.
//! - `import list` shows each tag with its counts.
//!
//! The import, the erase and the topics are the owner's acts, refused inside a job
//! (`client::OPERATORS`).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use clap::Subcommand;
use serde_json::Value;
use theseus_client::Conn;
use theseus_protocol::import::{
    ImportEpisodesParams, ImportEpisodesResult, ImportEraseParams, ImportEraseResult, ImportLine,
    ImportListResult, ImportPeopleParams, ImportPeopleResult, ImportRejected, ImportTopicsParams,
    ImportTopicsResult, NotesWrite,
};
use theseus_protocol::method;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::cmd::output;
use crate::harness;

/// A batch's lines at most.
pub const BATCH_LINES: usize = 256;
/// A batch's bytes past which it is sent (a longer line goes alone).
pub const BATCH_BYTES: usize = 4 << 20;
/// The pause between two batches.
pub(crate) const PAUSE: Duration = Duration::from_millis(20);

/// A batch's number in its run and the run's total, as the work board shows
/// them (theseus-jn17m). Only the last batch says it is the last (`batches ==
/// batch`), which ends the board's job; an earlier one's total is an estimate
/// kept above its own number, so a low guess never ends the job early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Numbered {
    pub batch: u32,
    pub batches: u32,
}

impl Numbered {
    pub(crate) fn of(batch: u32, estimate: u32, last: bool) -> Self {
        Self {
            batch,
            batches: if last { batch } else { estimate.max(batch + 1) },
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum ImportCmd {
    /// Import episode files (JSON Lines, episode format 1): each episode an imported session,
    /// closed and private. An episode imported before is skipped; one that grew (its stored
    /// messages are an exact prefix) has only its new messages appended; one whose stored
    /// messages changed is rejected and named, never overwritten.
    Openclaw {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Sync OpenClaw's own session stores: what changed since the last run, read
    /// read-only by the built-in exporter (Python, standard library only), each OpenClaw session
    /// one imported session that grows by append, scrubbed by the daemon as it is written. Then
    /// the people steps: the touched tags' handles, and the new messages read for people under
    /// the sweep's daily cap. State directory, the owner's sender ids and agents are `[import.openclaw]`
    /// in the config. The first run starts after the 2026-10-06 import (or --since); a nightly
    /// systemd user timer runs it (`scripts/user-service.sh sync-timer install`).
    Sync(crate::import_sync::SyncArgs),
    /// Import Claude Code's sessions: each session file under DIR (default
    /// ~/.claude/projects) an imported session, closed and private, its text scrubbed of secrets
    /// by the daemon as it is written. Thinking, bookkeeping lines and subagent files are left
    /// out and counted; a tool result is cut at 2,000 characters, saying so. A second run writes
    /// nothing new; a session file that grew since has its new messages appended. TAG
    /// defaults to the tag an earlier run made, else claude-code-<today>; `import erase --tag`
    /// takes it all back. Where `import sync` imports OpenClaw, its agents' workspaces' project
    /// directories (`*-openclaw-workspace*` under ~/.claude/projects) hold the same conversations:
    /// import the other project directories by DIR, not the whole tree.
    #[command(name = "claude-code")]
    ClaudeCode {
        dir: Option<PathBuf>,
        #[arg(long)]
        tag: Option<String>,
    },
    /// Import Codex's sessions: each rollout under DIR (default ~/.codex/sessions)
    /// as `import claude-code` imports Claude Code's. TAG defaults to the tag an earlier run
    /// made, else codex-<today>.
    Codex {
        dir: Option<PathBuf>,
        #[arg(long)]
        tag: Option<String>,
    },
    /// Import a Vestige dump (a file, or the `vestige*.json` files of a directory) as notes, once.
    Vestige { path: PathBuf },
    /// Import an agent's notes directory into memory (issue 127): each note read by the durable-versus-run-state
    /// rule (docs/design/agent-notes-rule.md). Without --write it is a preview: every note is listed with what the
    /// rule reads it as, and nothing is written. --write writes the durable ones (and the run-state ones with
    /// --keep-run-state), and counts only from your own terminal: an agent's process is refused. TAG defaults to
    /// notes-<today>; `import erase --tag` takes it back.
    Notes {
        dir: PathBuf,
        /// Write the notes the rule reads as durable. Without it nothing is written.
        #[arg(long)]
        write: bool,
        /// With --write, the notes the rule reads as run state too.
        #[arg(long, requires = "write")]
        keep_run_state: bool,
        #[arg(long)]
        tag: Option<String>,
    },
    /// Erase every session and node of a tag: each tombstoned, and the index told to forget it.
    Erase {
        #[arg(long)]
        tag: String,
        /// Why, in a few words, for the receipt.
        #[arg(long)]
        why: Option<String>,
    },
    /// Each tag with its sessions, nodes, erased sessions, and sources (default).
    List,
    /// Make a tag's sessions' topic labels the ontology's topics (a tree from their slash paths)
    /// and memberships (at most the topic kind's per session; the rest stay labels). From the
    /// stored labels; a second run changes nothing; the tag's erase takes them back.
    Topics {
        #[arg(long)]
        tag: String,
    },
    /// Make a tag's sessions' people the ontology's: each message author who is
    /// a person and each DM's other party, one person each with their handles (found by an
    /// exact handle first, never by a display name alone), and each session they spoke in or
    /// were the DM of, a membership. From the stored records, no model call; a second run
    /// changes nothing; the tag's erase takes them back. TAG may be left out when one tag is
    /// imported.
    ///
    /// With --propose: people from the sessions' text instead (theseus-wy7y). A model
    /// ([people] extract_profile) reads each session's human-facing text and names its people,
    /// Jev judges each, and each kept one is a proposal (`theseus ontology proposals`), never a
    /// membership. Paced by the machine's quiet, under --cap, resumable: a second run goes on
    /// from where the first stopped. --dry-run prints the sessions, tokens and projected cost.
    People {
        tag: Option<String>,
        /// Count what it would do, and write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Propose people from the sessions' text (a model and Jev; it costs money).
        #[arg(long)]
        propose: bool,
        /// --propose's spend cap for this run, in dollars.
        #[arg(long, default_value_t = 5.0, requires = "propose")]
        cap: f64,
    },
}

pub async fn run(conn: &mut Conn, json: bool, cmd: ImportCmd) -> Result<()> {
    match cmd {
        ImportCmd::Openclaw { files } => openclaw(conn, json, files).await,
        ImportCmd::Sync(a) => crate::import_sync::run(conn, json, a).await,
        ImportCmd::Vestige { path } => crate::thread_import::vestige(conn, json, &path).await,
        cmd @ ImportCmd::Notes { .. } => notes_cmd(conn, json, cmd).await,
        ImportCmd::ClaudeCode { dir, tag } => {
            harness::run::run(conn, json, harness::Source::ClaudeCode, dir, tag).await
        }
        ImportCmd::Codex { dir, tag } => {
            harness::run::run(conn, json, harness::Source::Codex, dir, tag).await
        }
        ImportCmd::Erase { tag, why } => {
            let v = conn
                .request(
                    method::IMPORT_ERASE,
                    serde_json::to_value(ImportEraseParams { tag, why })?,
                )
                .await?;
            output(json, v, |r: ImportEraseResult| {
                println!(
                    "erased {}: {} and {} tombstoned in {} ({:.0} ms); index: {}; topics: the \
                     memberships of {} emptied, {} taken away; {} taken away",
                    r.tag,
                    count(r.sessions, "session"),
                    count(r.nodes, "node"),
                    count(r.frames, "frame"),
                    r.ms,
                    r.index,
                    count(r.memberships, "session"),
                    count(r.topics, "topic"),
                    people_count(r.people),
                );
                Ok(())
            })
        }
        ImportCmd::Topics { tag } => {
            let v = conn
                .request(
                    method::IMPORT_TOPICS,
                    serde_json::to_value(ImportTopicsParams { tag })?,
                )
                .await?;
            output(json, v, |r: ImportTopicsResult| {
                print!("{}", topics(&r));
                Ok(())
            })
        }
        ImportCmd::People {
            tag,
            dry_run,
            propose,
            cap,
        } => {
            let tag = match tag {
                Some(t) => t,
                None => {
                    let v = conn.request(method::IMPORT_LIST, Value::Null).await?;
                    let l: ImportListResult = serde_json::from_value(v)?;
                    match l.tags.as_slice() {
                        [one] => one.tag.clone(),
                        [] => bail!("nothing is imported: no tag to read people from"),
                        many => bail!(
                            "name a tag: {} are imported ({})",
                            many.len(),
                            many.iter()
                                .map(|t| t.tag.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    }
                }
            };
            let v = conn
                .request(
                    method::IMPORT_PEOPLE,
                    serde_json::to_value(ImportPeopleParams {
                        tag,
                        dry_run,
                        propose,
                        cap_usd: propose.then_some(cap),
                    })?,
                )
                .await?;
            output(json, v, |r: ImportPeopleResult| {
                print!("{}", people(&r));
                Ok(())
            })
        }
        ImportCmd::List => {
            let v = conn.request(method::IMPORT_LIST, Value::Null).await?;
            output(json, v, |r: ImportListResult| {
                print!("{}", list(&r));
                Ok(())
            })
        }
    }
}

/// `import openclaw`: each file's counts, and its rejected lines.
async fn openclaw(conn: &mut Conn, json: bool, files: Vec<PathBuf>) -> Result<()> {
    for f in files {
        let r = file(conn, &f, None).await?;
        let v = serde_json::to_value(&r)?;
        let name = f.display().to_string();
        output(json, v, |r: ImportEpisodesResult| {
            print!("{}", lines(&name, &r));
            Ok(())
        })?;
    }
    Ok(())
}

/// One file, streamed a batch at a time: the batches' counts summed.
async fn file(
    conn: &mut Conn,
    path: &PathBuf,
    notes: Option<NotesWrite>,
) -> Result<ImportEpisodesResult> {
    let name = path.display().to_string();
    let f = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("opening {name}"))?;
    let f_len = f.metadata().await.map_or(0, |m| m.len());
    stream(conn, &name, (BufReader::new(f), f_len), notes).await
}

/// One file's lines, read from `reader` (`f_len` bytes, for the batches' estimate) and sent a batch at a time as
/// `name`: the batches' counts summed.
async fn stream(
    conn: &mut Conn,
    name: &str,
    (mut reader, f_len): (impl tokio::io::AsyncBufRead + Unpin, u64),
    notes: Option<NotesWrite>,
) -> Result<ImportEpisodesResult> {
    let name = name.to_string();
    let mut total = ImportEpisodesResult::default();
    let mut batch: Vec<ImportLine> = Vec::new();
    let estimate = f_len.div_ceil(BATCH_BYTES as u64).max(1) as u32;
    let mut sent = 0u32;
    let mut bytes = 0;
    let mut number = 0u64;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = reader
            .read_until(b'\n', &mut buf)
            .await
            .with_context(|| format!("reading {name}"))?;
        if n == 0 {
            break;
        }
        number += 1;
        match String::from_utf8(std::mem::take(&mut buf)) {
            Ok(text) => {
                if batch.len() >= BATCH_LINES || bytes >= BATCH_BYTES {
                    sent += 1;
                    let n = Numbered::of(sent, estimate, false);
                    send(
                        conn,
                        &name,
                        std::mem::take(&mut batch),
                        &mut total,
                        (n, notes),
                    )
                    .await?;
                    bytes = 0;
                    tokio::time::sleep(PAUSE).await;
                }
                bytes += text.len();
                batch.push(ImportLine { line: number, text });
            }
            Err(_) => {
                total.read += 1;
                total.rejected.push(ImportRejected {
                    line: number,
                    episode_id: None,
                    why: "not UTF-8".into(),
                });
            }
        }
    }
    if !batch.is_empty() {
        sent += 1;
        let n = Numbered::of(sent, estimate, true);
        send(conn, &name, batch, &mut total, (n, notes)).await?;
    }
    Ok(total)
}

async fn send(
    conn: &mut Conn,
    file: &str,
    lines: Vec<ImportLine>,
    total: &mut ImportEpisodesResult,
    (n, notes): (Numbered, Option<NotesWrite>),
) -> Result<()> {
    let p = ImportEpisodesParams {
        file: file.to_string(),
        lines,
        batch: Some(n.batch),
        batches: Some(n.batches),
        notes,
    };
    let v = conn
        .request(method::IMPORT_EPISODES, serde_json::to_value(p)?)
        .await?;
    let r: ImportEpisodesResult = serde_json::from_value(v)?;
    total.read += r.read;
    total.imported += r.imported;
    total.appended += r.appended;
    total.skipped += r.skipped;
    total.nodes += r.nodes;
    total.frames += r.frames;
    total.ms += r.ms;
    total.rejected.extend(r.rejected);
    Ok(())
}

/// The UTC day of `ms`, `2026-12-14` (the civil-from-days algorithm).
fn utc_day(ms: u64) -> String {
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The notes exporter, built in (Python, standard library only, reads only).
pub const NOTES_SCRIPT: &str = include_str!("../../../scripts/notes-export.py");

/// `import notes`'s arguments, to [`notes`].
async fn notes_cmd(conn: &mut Conn, json: bool, cmd: ImportCmd) -> Result<()> {
    let ImportCmd::Notes {
        dir,
        write,
        keep_run_state,
        tag,
    } = cmd
    else {
        bail!("not `import notes`");
    };
    let say = write.then_some(NotesWrite { keep_run_state });
    notes(conn, json, &dir, say, tag).await
}

/// `import notes`: the exporter's episodes of `dir`, sent as one file; the preview, or the write on the owner's say.
async fn notes(
    conn: &mut Conn,
    json: bool,
    dir: &std::path::Path,
    write: Option<NotesWrite>,
    tag: Option<String>,
) -> Result<()> {
    if !dir.is_dir() {
        bail!("{} is no directory", dir.display());
    }
    // The exporter follows no link, so a directory named through one is resolved here, by its owner's own act.
    let dir = &dir
        .canonicalize()
        .with_context(|| format!("resolving {}", dir.display()))?;
    let tag = tag.unwrap_or_else(|| format!("notes-{}", utc_day(theseus_protocol::now_unix_ms())));
    let out = tokio::process::Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(NOTES_SCRIPT)
        .arg("--root")
        .arg(dir)
        .arg("--tag")
        .arg(&tag)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("python3 did not start: the notes exporter needs it")?;
    let said = String::from_utf8_lossy(&out.stderr);
    // 3 is "no note": a directory with none to send.
    if !out.status.success() && out.status.code() != Some(3) {
        bail!("the notes exporter failed: {}", said.trim());
    }
    eprint!("{said}");
    // The exporter's lines are sent from memory: no copy of the notes is written anywhere.
    let name = dir.display().to_string();
    let len = out.stdout.len() as u64;
    let r = stream(conn, &name, (BufReader::new(&out.stdout[..]), len), write).await;
    let r = r?;
    let v = serde_json::to_value(&r)?;
    output(json, v, |r: ImportEpisodesResult| {
        print!("{}", lines(&name, &r));
        if write.is_none() {
            println!("A preview: nothing was written. `theseus import notes {name} --write` writes the durable ones.");
        }
        Ok(())
    })
}

fn people_count(n: u64) -> String {
    match n {
        1 => "1 person".into(),
        n => format!("{n} people"),
    }
}

fn count(n: u64, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// A file's counts, then each rejected line.
pub fn lines(name: &str, r: &ImportEpisodesResult) -> String {
    let appended = match r.appended {
        0 => String::new(),
        n => format!(", appended {n}"),
    };
    let mut out = format!(
        "{name}: read {}, imported {}{appended}, skipped {}, rejected {} ({} in {}, {:.0} ms)\n",
        r.read,
        r.imported,
        r.skipped,
        r.rejected.len(),
        count(r.nodes, "node"),
        count(r.frames, "frame"),
        r.ms
    );
    let mut rejected = r.rejected.clone();
    rejected.sort_by_key(|x| x.line);
    for x in &rejected {
        match &x.episode_id {
            Some(id) => out.push_str(&format!("  line {} ({id}): {}\n", x.line, x.why)),
            None => out.push_str(&format!("  line {}: {}\n", x.line, x.why)),
        }
    }
    out
}

/// What `import people` did, or would do, in a line.
pub fn people(r: &ImportPeopleResult) -> String {
    if let Some(p) = &r.propose {
        return propose(&r.tag, r.dry_run, p, r.ms);
    }
    format!(
        "people of {}{}: {} read, {} found ({} held already, {} {}){}; {} {}, {} memberships of \
         origin import{}; {} ({:.0} ms)\n",
        r.tag,
        if r.dry_run {
            " (dry run: nothing written)"
        } else {
            ""
        },
        count(r.sessions, "session"),
        people_count(r.people),
        r.held,
        r.made,
        if r.dry_run { "to declare" } else { "declared" },
        match r.excluded {
            0 => String::new(),
            n => format!(", {n} excluded (the owner, agents, bots)"),
        },
        count(r.joined, "session"),
        if r.dry_run { "to join" } else { "joined" },
        r.memberships,
        match r.capped {
            0 => String::new(),
            n => format!(", {} capped at {}", count(n, "session"), 12),
        },
        count(r.frames, "frame"),
        r.ms
    )
}

/// What `import people --propose` did, or would do (theseus-wy7y).
pub fn propose(
    tag: &str,
    dry_run: bool,
    p: &theseus_protocol::import::PeopleProposeReport,
    ms: f64,
) -> String {
    let mut out = match dry_run {
        true => format!(
            "people proposed from {tag} (dry run: no call): {} of {} to read ({} done before, {} \
             with no human-facing text), about {} tokens to {} ({}); projected ${:.4} with Jev's \
             (cap ${})\n",
            p.read,
            count(p.sessions, "session"),
            p.done_before,
            p.no_text,
            p.tokens,
            p.profile,
            p.model,
            p.projected_usd,
            p.cap_usd
        ),
        false => format!(
            "people proposed from {tag}: {} of {} read ({} done before, {} with no human-facing \
             text), {} candidates ({} excluded), {} judged by Jev, {} failed; spent ${:.4} of \
             ${} ({:.0} ms)\n",
            p.read,
            count(p.sessions, "session"),
            p.done_before,
            p.no_text,
            p.candidates,
            p.excluded,
            p.judged,
            p.failed,
            p.spent_usd,
            p.cap_usd,
            ms
        ),
    };
    if let Some(why) = &p.stopped {
        out.push_str(&format!("{why}\n"));
    } else if !dry_run {
        out.push_str("the proposals: theseus ontology proposals; accept: theseus ontology accept --min-confidence 0\n");
    }
    out
}

/// What `import topics` did, in a line.
pub fn topics(r: &ImportTopicsResult) -> String {
    format!(
        "topics of {}: {} read, {} labels as {} ({} declared now); {} joined now, {} held \
         from the import; {} capped, {} unplaced; {} ({:.0} ms)\n",
        r.tag,
        count(r.sessions, "session"),
        r.labels,
        count(r.topics, "topic"),
        r.made,
        count(r.joined, "session"),
        count(r.memberships, "membership"),
        r.capped,
        r.unplaced,
        count(r.frames, "frame"),
        r.ms
    )
}

/// The tags, one a line.
pub fn list(r: &ImportListResult) -> String {
    let mut out = String::new();
    if !r.unread.is_empty() {
        out.push_str(&format!(
            "{} records under the tags' prefix could not be read as a tag's counts: left as they are\n",
            r.unread.len()
        ));
    }
    if r.tags.is_empty() {
        out.push_str("no imports\n");
        return out;
    }
    for t in &r.tags {
        let sources: Vec<String> = t.sources.iter().map(|(s, n)| format!("{s} {n}")).collect();
        out.push_str(&format!(
            "{}: {}, {}, {} erased; {}\n",
            t.tag,
            count(t.sessions, "session"),
            count(t.nodes, "node"),
            t.erased,
            sources.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list says how many tag records could not be read and were left as they are (issue 46), before the
    /// tags that read; with none it says nothing of them.
    #[test]
    fn the_list_says_how_many_tag_records_could_not_be_read() {
        let r = ImportListResult {
            tags: vec![],
            unread: vec!["import.tag.a".into(), "import.tag.b".into()],
        };
        assert_eq!(
            list(&r),
            "2 records under the tags' prefix could not be read as a tag's counts: left as they are\n\
             no imports\n"
        );
        let none = ImportListResult::default();
        assert_eq!(list(&none), "no imports\n");
    }

    #[tokio::test]
    async fn a_full_final_import_batch_is_marked_final() {
        use tokio::io::AsyncWriteExt;
        for (count, text) in [
            (256usize, "{}\n".repeat(256)),
            (512, "{}\n".repeat(512)),
            (1, format!("{}\n", "x".repeat(BATCH_BYTES))),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("episodes.jsonl");
            std::fs::write(&path, text).unwrap();
            let (client, server) = tokio::io::duplex(65536);
            let (r, w) = tokio::io::split(client);
            let mut conn = Conn::over(r, w);
            let daemon = tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(server);
                let mut lines = BufReader::new(r).lines();
                let mut batches = Vec::new();
                while let Some(line) = lines.next_line().await.unwrap() {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    batches.push(req["params"].clone());
                    let reply = serde_json::json!({"jsonrpc": "2.0", "id": req["id"],
                        "result": ImportEpisodesResult::default()});
                    w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
                }
                batches
            });
            file(&mut conn, &path, None).await.unwrap();
            drop(conn);
            let batches = daemon.await.unwrap();
            assert_eq!(batches.len(), count.div_ceil(BATCH_LINES));
            let last = batches.last().unwrap();
            assert_eq!(last["batch"], last["batches"], "{last}");
        }
    }

    #[test]
    fn a_files_counts_and_its_rejected_lines_by_number() {
        let r = ImportEpisodesResult {
            read: 4,
            imported: 2,
            appended: 0,
            touched: Vec::new(),
            skipped: 0,
            rejected: vec![
                ImportRejected {
                    line: 4,
                    episode_id: Some("ep_ab".into()),
                    why: "imported before with another hash".into(),
                },
                ImportRejected {
                    line: 2,
                    episode_id: None,
                    why: "not JSON: EOF".into(),
                },
            ],
            nodes: 5,
            frames: 1,
            ms: 3.2,
        };
        assert_eq!(
            lines("reef.jsonl", &r),
            "reef.jsonl: read 4, imported 2, skipped 0, rejected 2 (5 nodes in 1 frame, 3 ms)\n  \
             line 2: not JSON: EOF\n  line 4 (ep_ab): imported before with another hash\n"
        );
    }

    /// `import people --propose`'s lines: a dry run's price, and a run
    /// stopped at its cap saying how to go on (theseus-wy7y).
    #[test]
    fn a_propose_runs_lines_say_its_price_and_its_stop() {
        let p = theseus_protocol::import::PeopleProposeReport {
            sessions: 4,
            done_before: 1,
            no_text: 1,
            read: 2,
            tokens: 1633,
            profile: "haiku".into(),
            model: "claude-haiku-5-5".into(),
            projected_usd: 0.0014,
            cap_usd: 5.0,
            ..Default::default()
        };
        assert_eq!(
            propose("tern-2026-05", true, &p, 1.0),
            "people proposed from tern-2026-05 (dry run: no call): 2 of 4 sessions to read (1 done \
             before, 1 with no human-facing text), about 1633 tokens to haiku (claude-haiku-5-5); \
             projected $0.0014 with Jev's (cap $5)\n"
        );
        let stopped = theseus_protocol::import::PeopleProposeReport {
            candidates: 3,
            excluded: 1,
            judged: 2,
            spent_usd: 0.5,
            cap_usd: 0.4,
            left: 2,
            stopped: Some("stopped at the cap: go on from the tag's mark".into()),
            ..p
        };
        assert_eq!(
            propose("tern-2026-05", false, &stopped, 40.0),
            "people proposed from tern-2026-05: 2 of 4 sessions read (1 done before, 1 with no \
             human-facing text), 3 candidates (1 excluded), 2 judged by Jev, 0 failed; spent \
             $0.5000 of $0.4 (40 ms)\nstopped at the cap: go on from the tag's mark\n"
        );
    }
}

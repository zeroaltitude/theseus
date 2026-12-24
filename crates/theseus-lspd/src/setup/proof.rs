//! One question, asked as Theseus will ask it (issue 161): the hub for a server, the server for a file's names and where the
//! first of them is used.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use theseus_lsp::broker::{hub_request, Attach, HubAsk, Served, HUB_SERVE, HUB_STATUS};
use theseus_lsp::known::{known, workspace_of, Language};
use theseus_lsp::types::{DocumentSymbol, DocumentSymbols};
use theseus_lsp::{Client, Options, Server};

/// How long a hub that was just started has to answer.
const HUB_UP_WITHIN: Duration = Duration::from_secs(20);

/// How long the server has to read the project, and to answer: rust-analyzer's first answer about uses takes most of a minute
/// on a large workspace.
const READY_WITHIN: Duration = Duration::from_secs(120);
const ANSWER_WITHIN: Duration = Duration::from_secs(120);

/// The most projects that are asked about.
const PROJECTS: usize = 8;

/// How much of the folders is looked at for a file to ask about.
const FOLDERS: usize = 4000;
const DEEP: usize = 7;
/// The largest file that is asked about.
const LARGEST: u64 = 400_000;

/// How many files of a project are asked about before one with a name to look for: a script of a few lines has none.
const FILES: usize = 5;

/// Files to ask about, and their project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub language: Language,
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
}

/// The first few projects of the languages `keys` in `folders`, each with a few files in order of name: something to ask about.
pub fn targets(home: &Path, folders: &[PathBuf], keys: &[String]) -> Vec<Target> {
    let languages: Vec<Language> = keys
        .iter()
        .filter_map(|k| Some(known(k)?.language()))
        .collect();
    let mut out: Vec<Target> = Vec::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = folders
        .iter()
        .filter_map(|f| Some((f.canonicalize().ok()?, 0)))
        .collect();
    let mut looked = 0;
    while let Some((dir, deep)) = queue.pop_front() {
        looked += 1;
        if looked > FOLDERS || out.len() > PROJECTS {
            break;
        }
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let (p, name) = (e.path(), e.file_name());
            let name = name.to_string_lossy();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                let skip = name.starts_with('.')
                    || matches!(
                        &*name,
                        "node_modules" | "target" | "venv" | "dist" | "build" | "vendor"
                    );
                if !skip && deep < DEEP {
                    queue.push_back((p, deep + 1));
                }
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            let of = languages
                .iter()
                .find(|l| l.extensions.iter().any(|x| x == ext));
            let (true, Some(l)) = (kind.is_file(), of) else {
                continue;
            };
            let small = e.metadata().is_ok_and(|m| (20..LARGEST).contains(&m.len()));
            let Some(root) = small.then(|| workspace_of(&p, l, Some(home))).flatten() else {
                continue;
            };
            match out.iter_mut().find(|t| t.root == root && t.language == *l) {
                Some(t) if t.files.len() < FILES => t.files.push(p),
                Some(_) => {}
                None => out.push(Target {
                    language: l.clone(),
                    root,
                    files: vec![p],
                }),
            }
        }
    }
    out.truncate(PROJECTS);
    out
}

/// Until the hub at `socket` answers.
pub async fn hub_up(socket: &Path) -> Result<()> {
    let by = Instant::now() + HUB_UP_WITHIN;
    loop {
        let got = hub_request(
            socket,
            HUB_STATUS,
            serde_json::Value::Null,
            Duration::from_secs(5),
        )
        .await;
        match got {
            Ok(Ok(_)) => return Ok(()),
            _ if Instant::now() < by => tokio::time::sleep(Duration::from_millis(100)).await,
            Ok(Err((_, why))) | Err(why) => bail!("it did not answer: {why}"),
        }
    }
}

/// The servers the hub at `socket` has now.
pub async fn warm(socket: &Path) -> Vec<String> {
    let ask = hub_request(
        socket,
        HUB_STATUS,
        serde_json::Value::Null,
        Duration::from_secs(5),
    )
    .await;
    let status = ask.ok().and_then(Result::ok);
    let status =
        status.and_then(|v| serde_json::from_value::<theseus_lsp::broker::HubStatus>(v).ok());
    let all = status.map(|s| s.brokers).unwrap_or_default();
    all.iter()
        .map(|b| format!("{} on {}", b.language, b.root.display()))
        .collect()
}

/// Why a question was not answered.
#[derive(Debug)]
pub enum No {
    /// The hub does not serve that project: another may be asked about.
    Refused(String),
    Failed(anyhow::Error),
}

/// Ask about `t`: what was answered, in words.
pub async fn ask(hub: &Path, t: &Target) -> std::result::Result<String, No> {
    let start = Instant::now();
    let ask = serde_json::json!(HubAsk {
        language: t.language.name.clone(),
        root: t.root.clone(),
    });
    let got = hub_request(hub, HUB_SERVE, ask, ANSWER_WITHIN).await;
    let served = match got.map_err(|e| No::Failed(anyhow!(e)))? {
        Ok(v) => serde_json::from_value::<Served>(v).map_err(|e| No::Failed(e.into()))?,
        Err((theseus_lsp::broker::HUB_REFUSED, why)) => return Err(No::Refused(why)),
        Err((_, why)) => return Err(No::Failed(anyhow!(why))),
    };
    let said = answer(&served.socket, t).await.map_err(No::Failed)?;
    Ok(format!("{said} {:.1} s.", start.elapsed().as_secs_f64()))
}

async fn answer(socket: &Path, t: &Target) -> Result<String> {
    let (r, w) = tokio::net::UnixStream::connect(socket).await?.into_split();
    let mut o = Options::new(&t.root);
    o.client_name = "theseus lsp setup".into();
    o.initialization_options = Attach {
        root: t.root.clone(),
    }
    .options();
    o.request_timeout = ANSWER_WITHIN;
    let (c, _events) = Client::start(Server::pipes(r, w), o).await?;
    let ready = c.wait_ready(READY_WITHIN).await.is_ok();
    let mut said = String::new();
    for f in &t.files {
        let name = f.file_name().unwrap_or_default().to_string_lossy();
        let names = match c.document_symbols(f).await? {
            DocumentSymbols::Nested(all) => all,
            DocumentSymbols::Flat(all) => {
                said = format!("{name}: {}.", named(all.len()));
                break;
            }
        };
        said = format!("{name}: {}.", named(count(&names)));
        let Some(s) = first_named(&names) else {
            continue;
        };
        let at = c.references(f, s.selection_range.start, false).await?;
        let found = match at.is_empty() {
            true => "no use of it was found",
            false => "where it is used was found",
        };
        said = format!("{name} has `{}`, and {found}.", s.name);
        break;
    }
    if !ready {
        said.push_str(" (It was still reading the project, so that may not be all.)");
    }
    // The connection ends; the server stays, warm, for the next question.
    c.notify("exit", serde_json::Value::Null);
    Ok(said)
}

fn named(n: usize) -> String {
    match n {
        1 => "one name in it".into(),
        n => format!("{n} names in it"),
    }
}

fn count(all: &[DocumentSymbol]) -> usize {
    all.iter().map(|s| 1 + count(&s.children)).sum()
}

/// The first function or type, which is what a person asks about.
fn first_named(all: &[DocumentSymbol]) -> Option<&DocumentSymbol> {
    const ASKED: [&str; 5] = ["function", "class", "struct", "enum", "interface"];
    all.iter().find(|s| ASKED.contains(&s.kind.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_of_each_project_is_found_and_none_of_what_was_installed() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().canonicalize().unwrap();
        for (p, text) in [
            ("projects/game/Cargo.toml", "[package]\nname = \"game\"\n"),
            ("projects/game/src/a.rs", "pub fn a() {} // and more"),
            ("projects/game/src/b.rs", "pub fn b() {} // and more"),
            ("projects/game/target/x.rs", "pub fn x() {} // and more"),
            ("projects/web/package.json", "{}"),
            (
                "projects/web/node_modules/y/y.js",
                "export const y = 1; // more",
            ),
            ("projects/web/src/w.ts", "export const w = 1; // more"),
            ("projects/loose.rs", "fn main() {} // in no project"),
        ] {
            let p = h.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let all = ["rust".to_string(), "typescript".to_string()];
        let got = targets(&h, &[h.join("projects")], &all);
        let files: Vec<&Path> = got
            .iter()
            .flat_map(|t| &t.files)
            .map(|f| f.strip_prefix(&h).unwrap())
            .collect();
        let want = [
            "projects/game/src/a.rs",
            "projects/game/src/b.rs",
            "projects/web/src/w.ts",
        ];
        assert_eq!(files, want.map(Path::new));
        assert_eq!(got[0].root, h.join("projects/game"));
        assert!(targets(&h, &[h.join("projects")], &["python".into()]).is_empty());
    }
}

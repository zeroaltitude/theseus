//! `theseus-lspd --config FILE`: serve one language server on one project (the crate's docs say how). It is run by the
//! service manager (`deploy/lsp`), and says on stderr what an operator needs, which is the service's log.
//!
//! ```text
//! theseus-lspd --config FILE            serve it until SIGTERM
//! theseus-lspd --config FILE --check    read the file and say what it would serve
//! theseus-lspd --config FILE --status   ask the broker that serves it how it is
//! theseus-lspd --hub --config FILE      the hub: a server for any workspace it serves, started at need (issue 144)
//! theseus-lspd --hub --config FILE --check | --status
//! theseus-lspd --version
//! ```
//!
//! In the library since issue 161: `theseus`, started under the name `theseus-lspd`, is this program too.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::config::Config;
use anyhow::{bail, Context, Result};
use tokio::signal::unix::{signal, SignalKind};

const USAGE: &str = "usage: theseus-lspd [--hub] --config FILE [--check | --status], or --version";

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Serve,
    Check,
    Status,
}

fn args() -> Result<(PathBuf, Do, bool)> {
    let (mut file, mut what, mut hub) = (None, Do::Serve, false);
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--config") => {
                file = Some(PathBuf::from(args.next().context("--config needs a file")?));
            }
            Some("--check") => what = Do::Check,
            Some("--status") => what = Do::Status,
            Some("--hub") => hub = true,
            _ => bail!("{} is no argument; {USAGE}", a.to_string_lossy()),
        }
    }
    Ok((file.context(USAGE)?, what, hub))
}

async fn hub_of(file: PathBuf, what: Do) -> Result<()> {
    use crate::hub::HubConfig;
    let cfg = HubConfig::load(&file, &|name| std::env::var(name).ok())?;
    match what {
        Do::Check => {
            println!(
                "hub at {}: serves {}; budget {} MiB, idle {} s; {} ({})",
                cfg.socket.display(),
                cfg.serves
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                cfg.memory_budget_mib,
                cfg.idle.as_secs(),
                cfg.languages.keys().cloned().collect::<Vec<_>>().join(", "),
                if cfg.launch == crate::hub::Launch::Systemd {
                    "systemd-run --user"
                } else {
                    "its own children"
                }
            );
            for (name, l) in cfg
                .languages
                .iter()
                .filter(|(_, l)| l.files.extensions.is_empty())
            {
                println!(
                    "{name}: no extensions are named, so Theseus never asks for it ({})",
                    l.command.join(" ")
                );
            }
            // What each language's broker may not see (issue 145), as its unit is given it.
            if cfg.launch == crate::hub::Launch::Systemd {
                for name in cfg.languages.keys() {
                    let hidden: Vec<String> = cfg
                        .hidden_for(name)
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect();
                    println!("{name}'s broker may not see: {}", hidden.join(" "));
                }
            }
            Ok(())
        }
        Do::Status => {
            let got = theseus_lsp::broker::hub_request(
                &cfg.socket,
                theseus_lsp::broker::HUB_STATUS,
                serde_json::Value::Null,
                std::time::Duration::from_secs(5),
            )
            .await
            .map_err(|e| anyhow::anyhow!("nothing answers at {}: {e}", cfg.socket.display()))?
            .map_err(|(_, w)| anyhow::anyhow!("{w}"))?;
            println!("{}", serde_json::to_string_pretty(&got)?);
            Ok(())
        }
        Do::Serve => {
            let mut term = signal(SignalKind::terminate())?;
            let mut int = signal(SignalKind::interrupt())?;
            crate::hub::run(cfg, async move {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = int.recv() => {}
                }
            })
            .await
        }
    }
}

async fn main_of() -> Result<()> {
    let (file, what, hub) = args()?;
    if hub {
        return hub_of(file, what).await;
    }
    let cfg = Config::load(&file, &|name| std::env::var(name).ok())?;
    match what {
        Do::Check => {
            println!(
                "{}: {} on {} ({}) at {}, settings {}",
                cfg.name,
                cfg.command.join(" "),
                cfg.root.display(),
                cfg.languages.join(", "),
                cfg.socket.display(),
                cfg.settings_hash()
            );
            Ok(())
        }
        Do::Status => {
            let s = crate::status(&cfg.socket).await?;
            println!("{}", serde_json::to_string_pretty(&s)?);
            Ok(())
        }
        Do::Serve => {
            let mut term = signal(SignalKind::terminate())?;
            let mut int = signal(SignalKind::interrupt())?;
            crate::run(cfg, async move {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = int.recv() => {}
                }
            })
            .await
        }
    }
}

/// The program, from its arguments to its exit status.
pub fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("theseus-lspd {}", crate::VERSION);
        return ExitCode::SUCCESS;
    }
    // One thread: a hub that takes over from another in place has no other one to leave behind.
    let run = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|rt| rt.block_on(main_of()));
    match run {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("theseus-lspd: {e:#}");
            ExitCode::FAILURE
        }
    }
}

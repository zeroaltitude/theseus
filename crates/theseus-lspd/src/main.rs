//! `theseus-lspd --config FILE`: serve one language server on one project (the crate's docs say how). It is run by the
//! service manager (`deploy/lsp`), and says on stderr what an operator needs, which is the service's log.
//!
//! ```text
//! theseus-lspd --config FILE            serve it until SIGTERM
//! theseus-lspd --config FILE --check    read the file and say what it would serve
//! theseus-lspd --config FILE --status   ask the broker that serves it how it is
//! theseus-lspd --version
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use theseus_lspd::config::Config;
use tokio::signal::unix::{signal, SignalKind};

const USAGE: &str = "usage: theseus-lspd --config FILE [--check | --status], or --version";

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Serve,
    Check,
    Status,
}

fn args() -> Result<(PathBuf, Do)> {
    let (mut file, mut what) = (None, Do::Serve);
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--config") => {
                file = Some(PathBuf::from(args.next().context("--config needs a file")?));
            }
            Some("--check") => what = Do::Check,
            Some("--status") => what = Do::Status,
            _ => bail!("{} is no argument; {USAGE}", a.to_string_lossy()),
        }
    }
    Ok((file.context(USAGE)?, what))
}

async fn main_of() -> Result<()> {
    let (file, what) = args()?;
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
            let s = theseus_lspd::status(&cfg.socket).await?;
            println!("{}", serde_json::to_string_pretty(&s)?);
            Ok(())
        }
        Do::Serve => {
            let mut term = signal(SignalKind::terminate())?;
            let mut int = signal(SignalKind::interrupt())?;
            theseus_lspd::run(cfg, async move {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = int.recv() => {}
                }
            })
            .await
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("theseus-lspd {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match main_of().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("theseus-lspd: {e:#}");
            ExitCode::FAILURE
        }
    }
}

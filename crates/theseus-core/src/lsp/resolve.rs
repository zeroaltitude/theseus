//! Finding rust-analyzer's binary at a start (build 263, item 1). rustup's
//! `rust-analyzer` on the job's `PATH` is a proxy: it runs the binary of the
//! toolchain the root pins (`rust-toolchain.toml`), and when that toolchain
//! lacks the component it exits at once with "Unknown binary 'rust-analyzer'
//! in official toolchain", which the board saw as a server that closed its
//! stdout at `initialize` (52 of 54 starts in the ledger).
//!
//! So for the preset's bare `rust-analyzer`, a start asks
//! `rustup which rust-analyzer` in the root, with the job's environment, and
//! runs the binary it names; where that fails, the binary of another
//! toolchain under rustup's home (`toolchains/<name>/bin/rust-analyzer`,
//! `stable-*` first, then the newest name); where there is none, the start
//! fails with what it tried and how to install the component. A command the
//! operator named (`[lsp.servers.rust-analyzer] command`), any other server,
//! and a host with no `rustup` on the job's `PATH` start as they are.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The longest `rustup which` may take.
const WHICH_WITHIN: Duration = Duration::from_secs(10);

/// The argv a start runs for `argv` on `root`, with the job's `env`.
pub(super) async fn argv(
    argv: &[String],
    root: &Path,
    env: &[(String, String)],
) -> Result<Vec<String>, String> {
    if argv.first().map(String::as_str) != Some("rust-analyzer") {
        return Ok(argv.to_vec());
    }
    let var = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    if !super::installed("rustup", var("PATH").as_deref()) {
        return Ok(argv.to_vec());
    }
    let home = var("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|h| Path::new(&h).join(".rustup")));
    let which = which(root, env).await;
    let found = pick(which, home.as_deref())?;
    let mut out = vec![found.display().to_string()];
    out.extend(argv[1..].iter().cloned());
    Ok(out)
}

/// `rustup which rust-analyzer` in `root`: the binary, or why not.
async fn which(root: &Path, env: &[(String, String)]) -> Result<PathBuf, String> {
    let mut cmd = tokio::process::Command::new("rustup");
    cmd.args(["which", "rust-analyzer"])
        .current_dir(root)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = theseus_kernel::children::spawn(
        theseus_kernel::children::Kind::Owned,
        || cmd.spawn(),
        tokio::process::Child::id,
    )
    .map_err(|e| format!("could not run it: {e}"))?;
    let out = tokio::time::timeout(WHICH_WITHIN, child.wait_with_output())
        .await
        .map_err(|_| format!("no answer within {} s", WHICH_WITHIN.as_secs()))?
        .map_err(|e| e.to_string())?;
    let said = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if !out.status.success() {
        let why = said(&out.stderr);
        let first = why.lines().next().unwrap_or("it failed").to_string();
        return Err(first);
    }
    Ok(PathBuf::from(said(&out.stdout)))
}

fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The binary to run: `which`'s when it names one, else the first of the
/// toolchains under `home` that has one (`stable-*`, then the newest name),
/// else an error that names both tries and the fix.
pub(super) fn pick(which: Result<PathBuf, String>, home: Option<&Path>) -> Result<PathBuf, String> {
    let said = match which {
        Ok(p) if executable(&p) => return Ok(p),
        Ok(p) => format!("named {}, which is not a program", p.display()),
        Err(why) => why,
    };
    let toolchains = home.map(|h| h.join("toolchains"));
    let mut names: Vec<String> = toolchains
        .as_deref()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| executable(&own_binary(toolchains.as_deref(), n)))
        .collect();
    names.sort_by(|a, b| {
        let stable = |n: &str| n.starts_with("stable-");
        stable(b).cmp(&stable(a)).then_with(|| b.cmp(a))
    });
    if let Some(n) = names.first() {
        return Ok(own_binary(toolchains.as_deref(), n));
    }
    let looked = toolchains.map_or_else(
        || {
            "no rustup home was found (neither RUSTUP_HOME nor HOME is in the job's environment)"
                .into()
        },
        |d| format!("no toolchain under {} has bin/rust-analyzer", d.display()),
    );
    Err(format!(
        "rust-analyzer is in no toolchain here: `rustup which rust-analyzer` in the root said \
         \"{said}\", and {looked}. `rustup component add rust-analyzer` in the root installs it \
         for the toolchain the root pins"
    ))
}

fn own_binary(toolchains: Option<&Path>, name: &str) -> PathBuf {
    toolchains
        .unwrap_or(Path::new("/"))
        .join(name)
        .join("bin/rust-analyzer")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(home: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let bin = home.join("toolchains").join(name).join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let p = bin.join("rust-analyzer");
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    /// `rustup which`'s answer first; else a toolchain's own binary, stable
    /// first, then the newest; else an error naming both tries and the fix.
    #[test]
    fn rust_analyzer_is_found_in_the_pinned_toolchain_or_another() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("toolchains/1.98.1-x86_64-unknown-linux-gnu/bin"))
            .unwrap();
        let unknown =
            || Err("error: Unknown binary 'rust-analyzer' in official toolchain".to_string());
        let e = pick(unknown(), Some(home)).unwrap_err();
        assert!(
            e.contains("Unknown binary 'rust-analyzer'")
                && e.contains("no toolchain under")
                && e.contains("rustup component add rust-analyzer"),
            "{e}"
        );
        let old = tool(home, "1.90.0-x86_64-unknown-linux-gnu");
        assert_eq!(pick(unknown(), Some(home)).unwrap(), old);
        let newer = tool(home, "1.97.0-x86_64-unknown-linux-gnu");
        assert_eq!(pick(unknown(), Some(home)).unwrap(), newer);
        let stable = tool(home, "stable-x86_64-unknown-linux-gnu");
        assert_eq!(pick(unknown(), Some(home)).unwrap(), stable);
        // The pinned toolchain's own, when `rustup which` names one.
        assert_eq!(pick(Ok(old.clone()), Some(home)).unwrap(), old);
        // A name that is no program is passed over, and said.
        let gone = home.join("nothing");
        assert_eq!(pick(Ok(gone), Some(home)).unwrap(), stable);
        let e = pick(unknown(), None).unwrap_err();
        assert!(e.contains("no rustup home was found"), "{e}");
    }

    /// Any server but the preset's bare `rust-analyzer`, and a host without
    /// rustup, start as named.
    #[tokio::test]
    async fn only_the_bare_rust_analyzer_is_resolved() {
        let root = Path::new("/");
        let fake = vec!["theseus-lsp-fake".to_string()];
        assert_eq!(argv(&fake, root, &[]).await.unwrap(), fake);
        let ra = vec!["rust-analyzer".to_string()];
        let no_rustup = [("PATH".to_string(), "/nonexistent".to_string())];
        assert_eq!(argv(&ra, root, &no_rustup).await.unwrap(), ra);
    }
}

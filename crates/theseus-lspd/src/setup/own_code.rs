//! The always-on servers for Theseus's own code (issue 161), offered only where a checkout of it is. The hub does not serve its
//! Rust (it names its own toolchain), and it is large: each server is held warm on a clean clone of its main, which a timer
//! moves. The files are those of `deploy/lsp`, built into this program and fitted to this machine.
//!
//! **The clone is the setup's by a file of the setup's in it** (`.git/theseus-lsp-setup`, on the list as any other), and is
//! taken away only when git knows of nothing in it that is not its repository's.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use super::files::{Sums, Want, Whose};
use super::machine::{gb, Machine, Server};
use super::place::Places;

/// The repository, as this program was built from it: the only one that is cloned, whatever a checkout says.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Moves the clone.
pub const TIMER: &str = "theseus-lsp-served@theseus.timer";
const MOVES: &str = "theseus-lsp-served@theseus.service";

/// The folders below a named one that are looked at for a checkout.
const LOOKED_AT: usize = 500;

/// One service: its name, the language it is for, and its settings as `deploy/lsp` has them.
struct Service {
    name: &'static str,
    key: &'static str,
    settings: &'static str,
    /// The part of the clone it serves.
    part: &'static str,
}

const SERVICES: [Service; 3] = [
    Service {
        name: "rust-theseus",
        key: "rust",
        settings: include_str!("../../../../deploy/lsp/rust-theseus.toml"),
        part: "",
    },
    Service {
        name: "py-theseus",
        key: "python",
        settings: include_str!("../../../../deploy/lsp/py-theseus.toml"),
        part: "",
    },
    Service {
        name: "ts-theseus",
        key: "typescript",
        settings: include_str!("../../../../deploy/lsp/ts-theseus.toml"),
        part: "cockpit",
    },
];

/// The units' files, by name.
const UNITS: [(&str, &str); 3] = [
    (
        "theseus-lsp@.service",
        include_str!("../../../../deploy/lsp/theseus-lsp@.service"),
    ),
    (
        "theseus-lsp-served@.service",
        include_str!("../../../../deploy/lsp/theseus-lsp-served@.service"),
    ),
    (
        "theseus-lsp-served@.timer",
        include_str!("../../../../deploy/lsp/theseus-lsp-served@.timer"),
    ),
];

const MOVE_SCRIPT: &str = include_str!("../../../../deploy/lsp/served-checkout.sh");

/// The clone's place.
pub fn clone_at(p: &Places) -> PathBuf {
    p.home.join(".local/share/theseus-lsp/served/theseus")
}

/// The setup's own file in the clone.
fn mark(p: &Places) -> PathBuf {
    clone_at(p).join(".git/theseus-lsp-setup")
}

fn script(p: &Places) -> PathBuf {
    p.broker.with_file_name("served-checkout.sh")
}

fn settings(p: &Places, s: &Service) -> PathBuf {
    p.config.join(format!("{}.toml", s.name))
}

pub fn unit_of(name: &str) -> String {
    format!("theseus-lsp@{name}.service")
}

fn limit(p: &Places, s: &Service) -> PathBuf {
    p.units.join(format!("{}.d/memory.conf", unit_of(s.name)))
}

/// Every place the setup may write for this.
pub fn places(p: &Places) -> Vec<PathBuf> {
    let mut out = vec![script(p), mark(p)];
    out.extend(UNITS.iter().map(|(n, _)| p.units.join(n)));
    out.extend(SERVICES.iter().flat_map(|s| [settings(p, s), limit(p, s)]));
    out
}

/// The units it starts, the clone's mover first: each with the drop-ins of the setup's own.
pub fn units(p: &Places) -> Vec<(String, Vec<PathBuf>)> {
    let mut out = vec![
        (TIMER.to_string(), Vec::new()),
        (MOVES.to_string(), Vec::new()),
    ];
    out.extend(
        SERVICES
            .iter()
            .map(|s| (unit_of(s.name), vec![limit(p, s)])),
    );
    out
}

/// Whether it was set up here before.
pub fn is_set_up(p: &Places, sums: &Sums) -> bool {
    SERVICES
        .iter()
        .any(|s| sums.whose(&settings(p, s)) == Whose::Ours)
}

/// A checkout of Theseus in one of `folders`, two folders deep: its own `origin` names this repository.
pub fn checkout(folders: &[PathBuf]) -> Option<PathBuf> {
    let below = |d: &PathBuf| {
        std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .take(LOOKED_AT)
            .flatten()
            .map(|e| e.path())
    };
    let one: Vec<PathBuf> = folders.iter().flat_map(below).collect();
    let two: Vec<PathBuf> = one
        .iter()
        .filter(|d| !d.join(".git").exists())
        .flat_map(below)
        .collect();
    one.into_iter().chain(two).find(|d| {
        let config = std::fs::read_to_string(d.join(".git/config")).unwrap_or_default();
        d.join("crates/theseusd/Cargo.toml").is_file()
            && config.lines().any(|l| names(l, REPOSITORY))
    })
}

/// Whether a line of git's config is a `url` of `repository`, by whichever way git reaches it.
fn names(line: &str, repository: &str) -> bool {
    let Some(url) = line.trim().strip_prefix("url = ") else {
        return false;
    };
    let path = |u: &str| {
        let u = u
            .trim()
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .replace(':', "/");
        let mut parts: Vec<String> = u.rsplit('/').take(2).map(str::to_lowercase).collect();
        parts.reverse();
        parts.join("/")
    };
    path(url) == path(repository)
}

/// The question, which says what it costs.
pub fn question(m: &Machine, checkout: &Path) -> String {
    format!(
        "\n{} is a checkout of Theseus itself, whose Rust code the servers above do not serve. It can have servers of its own that\n\
         are always on: up to {} for Rust, a clone of {REPOSITORY} that is moved to its main every five minutes\n\
         (~/.local/share/theseus-lsp/served/theseus), and that main's build scripts run in it. Set those up too? [y/N]",
        m.short(checkout),
        gb(rust_limit(m)),
    )
}

/// A third of the memory, and no more than the 8 GB that hold all but the heaviest use (docs/lsp-service.md, "Memory").
fn rust_limit(m: &Machine) -> u64 {
    (m.memory_mib / 3 / 512 * 512).clamp(1024, 8192)
}

/// The files, for the servers of `found`; and Theseus's lines for them.
pub fn wants(m: &Machine, p: &Places, found: &[Server]) -> (Vec<Want>, String) {
    let file = |path: PathBuf, text: String, mode: u32| Want {
        path,
        bytes: text.into(),
        mode,
    };
    let mut out = vec![file(script(p), MOVE_SCRIPT.into(), 0o755)];
    out.extend(
        UNITS
            .iter()
            .map(|(n, t)| file(p.units.join(n), (*t).into(), 0o644)),
    );
    let mut lines = String::new();
    for s in &SERVICES {
        let Some(server) = found.iter().find(|f| f.key == s.key) else {
            continue;
        };
        let Some(at) = &server.at else { continue };
        out.push(file(settings(p, s), fitted(m, s, server, at), 0o600));
        let max = if s.key == "rust" { rust_limit(m) } else { 1024 };
        let limit_text = format!("# This service's memory limit, by `theseus lsp setup`: past it, it is ended and started again.\n[Service]\nMemoryMax={max}M\n");
        out.push(file(limit(p, s), limit_text, 0o644));
        let extensions = theseus_lsp::known::known(s.key).map_or(&[][..], |k| k.extensions);
        let root = clone_at(p).join(s.part);
        lines.push_str(&format!(
            "\n[lsp.servers.{}]\nextensions = {extensions:?}\nroot = {:?}\nconnect = {:?}\n",
            s.name,
            root.display().to_string().trim_end_matches('/'),
            p.runtime
                .join("theseus-lsp")
                .join(format!("{}.sock", s.name))
                .display()
                .to_string(),
        ));
    }
    (out, lines)
}

/// `deploy/lsp`'s settings for `s` with this machine's program, `PATH` and memory.
fn fitted(m: &Machine, s: &Service, server: &Server, at: &Path) -> String {
    let quoted = |s: String| toml::Value::String(s).to_string();
    let program = quoted(m.short(at));
    let dirs: Vec<String> = server
        .path
        .iter()
        .map(|d| m.short(d).replacen("~/", "$HOME/", 1))
        .collect();
    let mut out = String::new();
    for line in s.settings.lines() {
        if let Some(rest) = line.strip_prefix("command = [\"") {
            let after = rest.split_once('"').map_or("]", |(_, a)| a);
            out.push_str(&format!("command = [{program}{after}\n"));
        } else if line.starts_with("PATH = ") {
            let path = format!("{}:/usr/local/bin:/usr/bin:/bin", dirs.join(":"));
            out.push_str(&format!("PATH = {}\n", quoted(path)));
        } else if line.starts_with("keep_free_mib = ") {
            out.push_str(&format!("keep_free_mib = {}\n", m.memory_mib / 2));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// `git ARGS`, in `dir` when it is given; what it said.
fn git(dir: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut c = Command::new("git");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    let out = c
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .context("git")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The clone, made where there is none, and its mark, which is then the setup's to write. One that is there and is not the
/// setup's stays as it is, and is not used.
pub fn clone_it(p: &Places, sums: &Sums) -> Result<Option<Want>> {
    let at = clone_at(p);
    if at.exists() {
        if sums.whose(&mark(p)) != Whose::Ours {
            bail!(
                "{} is there already, and is not this command's",
                at.display()
            );
        }
        return Ok(None);
    }
    println!("Cloning {REPOSITORY} (this takes a while)...");
    std::fs::create_dir_all(at.parent().context("the clone's folder")?)?;
    let to = at.display().to_string();
    git(
        None,
        &[
            "clone",
            "--quiet",
            "--single-branch",
            "--branch",
            "main",
            REPOSITORY,
            &to,
        ],
    )?;
    Ok(Some(Want {
        path: mark(p),
        bytes: format!("{REPOSITORY}\n").into(),
        mode: 0o600,
    }))
}

/// Why the clone stays when all is taken away; none when there is nothing in it but its repository's.
pub fn keeps(p: &Places) -> Option<String> {
    /// What a build or an install makes.
    const MADE: [&str; 5] = ["target", "node_modules", "dist", ".venv", "__pycache__"];
    let at = clone_at(p);
    let ask = |args: &[&str]| git(Some(&at), args);
    let looked = || -> Result<Option<String>> {
        for l in ask(&["status", "--porcelain", "--ignored"])?.lines() {
            let (kind, path) = l.split_at(3.min(l.len()));
            let made = path.trim_matches('"').split('/').any(|c| MADE.contains(&c));
            if kind != "!! " || !made {
                return Ok(Some(format!("it holds {path}")));
            }
        }
        if !ask(&["stash", "list"])?.is_empty() {
            return Ok(Some("it holds a stash".into()));
        }
        if ask(&["worktree", "list"])?.lines().count() > 1 {
            return Ok(Some("another working tree is made from it".into()));
        }
        let own = ask(&[
            "log",
            "--oneline",
            "-1",
            "HEAD",
            "--branches",
            "--tags",
            "--not",
            "--remotes",
        ])?;
        Ok((!own.is_empty()).then(|| format!("it holds a commit of its own: {}", own.trim())))
    };
    looked().unwrap_or_else(|e| Some(format!("{e:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(home: &Path) -> Machine {
        Machine {
            home: home.to_path_buf(),
            path: Vec::new(),
            memory_mib: 24_000,
            rustup: home.join(".rustup"),
        }
    }

    fn places_in(home: &Path) -> Places {
        Places {
            home: home.to_path_buf(),
            runtime: "/run/user/1000".into(),
            config: home.join(".config/theseus-lsp"),
            units: home.join(".config/systemd/user"),
            broker: home.join(".local/lib/theseus-lsp/theseus-lspd"),
            own: home.join(".theseus/lsp"),
        }
    }

    #[test]
    fn a_checkout_is_theseuss_by_its_origin_however_git_reaches_it() {
        for url in [
            "\turl = https://github.com/zeroaltitude/theseus.git",
            "\turl = git@github.com:zeroaltitude/theseus.git",
            "url = ssh://git@github.com/zeroaltitude/Theseus",
        ] {
            assert!(
                names(url, "https://github.com/zeroaltitude/theseus"),
                "{url}"
            );
        }
        assert!(!names(
            "\turl = https://github.com/someone/theseus.git",
            REPOSITORY
        ));
        assert!(!names("\tfetch = zeroaltitude/theseus", REPOSITORY));
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("projects/mine/theseus");
        std::fs::create_dir_all(at.join(".git")).unwrap();
        std::fs::create_dir_all(at.join("crates/theseusd")).unwrap();
        std::fs::write(at.join("crates/theseusd/Cargo.toml"), "").unwrap();
        let folders = [d.path().join("projects")];
        assert_eq!(checkout(&folders), None, "no origin");
        std::fs::write(
            at.join(".git/config"),
            format!("[remote \"origin\"]\n\turl = {REPOSITORY}.git\n"),
        )
        .unwrap();
        assert_eq!(checkout(&folders), Some(at));
    }

    /// The files of `deploy/lsp`, for this machine: each read by the broker's own code, with the program that was found and none
    /// of the example's.
    #[test]
    fn its_files_are_the_examples_fitted_to_the_machine() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(h.join(".local/share/theseus-lsp/served/theseus/cockpit")).unwrap();
        let (m, p) = (machine(&h), places_in(&h));
        let server = |key, at: &str, path: Vec<PathBuf>| Server {
            key,
            language: key,
            program: key,
            at: Some(h.join(at)),
            path,
            get: String::new(),
            note: None,
        };
        let found = [
            server(
                "rust",
                ".rustup/toolchains/stable-aarch64-unknown-linux-gnu/bin/rust-analyzer",
                vec![h.join(".cargo/bin")],
            ),
            server("typescript", "ts/.bin/tsc", vec!["/opt/node/bin".into()]),
        ];
        let (all, lines) = wants(&m, &p, &found);
        let known = places(&p);
        assert!(
            all.iter().all(|w| known.contains(&w.path)),
            "each is one of the setup's places"
        );
        let vars = |n: &str| match n {
            "HOME" => Some(h.display().to_string()),
            "XDG_RUNTIME_DIR" => Some("/run/user/1000".into()),
            _ => None,
        };
        let text = |name: &str| {
            let w = all.iter().find(|w| w.path.ends_with(name)).unwrap();
            String::from_utf8(w.bytes.clone()).unwrap()
        };
        let rust = crate::config::Config::parse("rust-theseus", &text("rust-theseus.toml"), &vars)
            .unwrap();
        assert!(rust.command[0].contains("aarch64"), "{:?}", rust.command);
        assert_eq!(rust.rest.unwrap().keep_free_mib, 12_000);
        let ts =
            crate::config::Config::parse("ts-theseus", &text("ts-theseus.toml"), &vars).unwrap();
        assert_eq!(ts.command[1..], ["--lsp", "--stdio"]);
        assert!(
            ts.env[0].1.starts_with("/opt/node/bin:/usr/local/bin"),
            "{:?}",
            ts.env
        );
        assert!(
            !all.iter().any(|w| w.path.ends_with("py-theseus.toml")),
            "ty was not found"
        );
        assert!(text("theseus-lsp@rust-theseus.service.d/memory.conf").contains("MemoryMax=7680M"));
        let t: toml::Table = lines.parse().unwrap();
        let servers = t["lsp"]["servers"].as_table().unwrap();
        assert_eq!(
            servers["rust-theseus"]["connect"].as_str(),
            Some("/run/user/1000/theseus-lsp/rust-theseus.sock")
        );
        assert_eq!(
            servers["ts-theseus"]["root"].as_str(),
            Some(ts.root.display().to_string().as_str())
        );
    }

    #[test]
    fn a_clone_with_anything_of_the_persons_in_it_stays() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().canonicalize().unwrap();
        let p = places_in(&h);
        let run = |dir: &Path, args: &[&str]| {
            let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.test"];
            all.extend(args);
            git(Some(dir), &all).unwrap()
        };
        let up = h.join("up");
        std::fs::create_dir_all(&up).unwrap();
        run(&up, &["init", "-q", "-b", "main"]);
        std::fs::write(up.join(".gitignore"), "target\nnotes.txt\n").unwrap();
        run(&up, &["add", "."]);
        run(&up, &["commit", "-q", "-m", "one"]);
        let at = clone_at(&p);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        git(
            None,
            &[
                "clone",
                "-q",
                &up.display().to_string(),
                &at.display().to_string(),
            ],
        )
        .unwrap();
        run(&at, &["checkout", "-q", "--detach"]);
        std::fs::create_dir(at.join("target")).unwrap();
        std::fs::write(at.join("target/x"), "built").unwrap();
        assert_eq!(keeps(&p), None, "what was built there is nobody's");
        std::fs::write(at.join("notes.txt"), "mine").unwrap();
        assert!(
            keeps(&p).unwrap().contains("notes.txt"),
            "ignored, and still the person's"
        );
        std::fs::remove_file(at.join("notes.txt")).unwrap();
        std::fs::write(at.join("new"), "mine").unwrap();
        assert!(keeps(&p).unwrap().contains("new"));
        run(&at, &["add", "new"]);
        run(&at, &["commit", "-q", "-m", "mine"]);
        assert!(keeps(&p).unwrap().contains("commit of its own"));
        run(&at, &["branch", "kept"]);
        run(&at, &["checkout", "-q", "--detach", "HEAD~1"]);
        assert!(
            keeps(&p).unwrap().contains("commit of its own"),
            "on a branch too"
        );
    }
}

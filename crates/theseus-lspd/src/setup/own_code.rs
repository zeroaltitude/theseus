//! The always-on servers for Theseus's own code (issue 161), offered only where a checkout of it is. The hub does not serve its
//! Rust (it names its own toolchain), and it is large: each server is held warm on a clean clone of its main, which a timer
//! moves. The files are those of `deploy/lsp`, built into this program and fitted to this machine.
//!
//! **Which of them are the setup's is what its list says** ([`listed`]): one that a person made by hand from the same template is theirs.
//! **The clone is never deleted by this**: git may know of work in it, or not. It is named, with the command that does.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use super::files::{Sums, Want};
use super::hub_file::{path, path_of};
use super::machine::{gb, Machine, Server};
use super::place::Places;
use super::units::Own;

/// The repository, as this program was built from it: the only one that is cloned, whatever a checkout says.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Moves the clone.
pub const TIMER: &str = "theseus-lsp-served@theseus.timer";
pub const MOVES: &str = "theseus-lsp-served@theseus.service";

/// The folders below a named one that are looked at for a checkout.
const LOOKED_AT: usize = 500;

/// One service: its name, the language it is for, and its settings as `deploy/lsp` has them.
struct Service {
    name: &'static str,
    key: &'static str,
    language: &'static str,
    settings: &'static str,
    /// The part of the clone it serves.
    part: &'static str,
}

const SERVICES: [Service; 3] = [
    Service {
        name: "rust-theseus",
        key: "rust",
        language: "Rust",
        settings: include_str!("../../../../deploy/lsp/rust-theseus.toml"),
        part: "",
    },
    Service {
        name: "py-theseus",
        key: "python",
        language: "Python",
        settings: include_str!("../../../../deploy/lsp/py-theseus.toml"),
        part: "",
    },
    Service {
        name: "ts-theseus",
        key: "typescript",
        language: "TypeScript",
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

/// What moves the clone.
pub fn script(p: &Places) -> PathBuf {
    p.broker.with_file_name("served-checkout.sh")
}

fn settings(p: &Places, s: &Service) -> PathBuf {
    p.config.join(format!("{}.toml", s.name))
}

/// The name of the unit for the language `key`.
pub fn unit_of(key: &str) -> Option<String> {
    SERVICES.iter().find(|s| s.key == key).map(unit_name)
}

fn unit_name(s: &Service) -> String {
    format!("theseus-lsp@{}.service", s.name)
}

fn limit(p: &Places, s: &Service) -> PathBuf {
    p.units.join(format!("{}.d/memory.conf", unit_name(s)))
}

/// Every place the setup may write for this.
pub fn places(p: &Places) -> Vec<PathBuf> {
    let mut out = shared(p);
    out.extend(SERVICES.iter().flat_map(|s| [settings(p, s), limit(p, s)]));
    out
}

/// Those that a service a person made by hand may use as well: the script and the units' templates.
pub fn shared(p: &Places) -> Vec<PathBuf> {
    let mut out = vec![script(p)];
    out.extend(UNITS.iter().map(|(n, _)| p.units.join(n)));
    out
}

/// The languages whose service the setup made here, by its list.
pub fn listed(p: &Places, sums: &Sums) -> Vec<&'static str> {
    let has = |s: &&Service| sums.has(&settings(p, s));
    SERVICES.iter().filter(has).map(|s| s.key).collect()
}

/// The languages of `found` that could have a service and have none.
pub fn could(p: &Places, sums: &Sums, found: &[Server]) -> Vec<&'static str> {
    let has = listed(p, sums);
    let there = |k: &str| found.iter().any(|f| f.key == k && f.at.is_some());
    SERVICES
        .iter()
        .map(|s| s.key)
        .filter(|k| !has.contains(k) && there(k))
        .collect()
}

/// The unit of the service for `key`.
pub fn unit(p: &Places, key: &str) -> Option<Own> {
    let s = SERVICES.iter().find(|s| s.key == key)?;
    Some(Own {
        name: unit_name(s),
        file: p.units.join("theseus-lsp@.service"),
        drop_ins: vec![limit(p, s)],
    })
}

/// The units that serve the languages `keys`, the clone's mover first; none for none.
pub fn units(p: &Places, keys: &[&str]) -> Vec<Own> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mover = |name: &str, file: &str| Own {
        name: name.into(),
        file: p.units.join(file),
        drop_ins: Vec::new(),
    };
    let mut out = vec![
        mover(TIMER, "theseus-lsp-served@.timer"),
        mover(MOVES, "theseus-lsp-served@.service"),
    ];
    out.extend(keys.iter().filter_map(|k| unit(p, k)));
    out
}

/// The files of the service for `key` alone.
pub fn files_of(p: &Places, key: &str) -> Vec<PathBuf> {
    let of = SERVICES.iter().filter(|s| s.key == key);
    of.flat_map(|s| [settings(p, s), limit(p, s)]).collect()
}

/// A checkout of Theseus in one of `folders`, two folders deep: its own `origin` is this repository.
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
    let is = |d: &PathBuf| d.join("crates/theseusd/Cargo.toml").is_file() && is_of_repository(d);
    one.into_iter().chain(two).find(is)
}

/// The toolchain the checkout names and this machine has not, in words, with the command that gets it: rust-analyzer reads the code with that
/// one and installs none.
pub fn lacks_toolchain(m: &Machine, checkout: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(checkout.join("rust-toolchain.toml")).ok()?;
    let t: toml::Table = text.parse().ok()?;
    let channel = t.get("toolchain")?.get("channel")?.as_str()?.to_string();
    let has = std::fs::read_dir(m.rustup.join("toolchains"))
        .ok()?
        .flatten()
        .any(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n == channel.as_str() || n.starts_with(&format!("{channel}-"))
        });
    // rustup reads there which one, and its parts.
    let get = format!(
        "cd {} && rustup toolchain install",
        super::steps::shell(&checkout.display().to_string())
    );
    let channel = channel
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(40)
        .collect();
    (!has).then_some((channel, get))
}

/// Whether the checkout `d` has this repository for its `origin`.
fn is_of_repository(d: &Path) -> bool {
    let config = std::fs::read_to_string(d.join(".git/config")).unwrap_or_default();
    origin(&config).is_some_and(|u| address(&u) == address(REPOSITORY))
}

/// The `url` of `[remote "origin"]` in git's config.
fn origin(config: &str) -> Option<String> {
    let mut lines = config.lines().map(str::trim);
    lines.find(|l| *l == "[remote \"origin\"]")?;
    lines.take_while(|l| !l.starts_with('[')).find_map(|l| {
        Some(
            l.strip_prefix("url")?
                .trim_start()
                .strip_prefix('=')?
                .trim()
                .to_string(),
        )
    })
}

/// A repository's address without the way git reaches it: `host/owner/name`.
fn address(url: &str) -> String {
    let u = url
        .trim()
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_lowercase();
    let u = u.split_once("://").map_or(u.as_str(), |(_, rest)| rest);
    let u = u.split_once('@').map_or(u, |(_, rest)| rest);
    u.replacen(':', "/", 1)
}

/// What the services for `keys` may hold at most, in words.
pub fn costs(m: &Machine, keys: &[&str]) -> String {
    let of = SERVICES.iter().filter(|s| keys.contains(&s.key));
    let all: Vec<String> = of
        .map(|s| format!("{} for {}", gb(most(m, s)), s.language))
        .collect();
    all.join(", ")
}

fn most(m: &Machine, s: &Service) -> u64 {
    match s.key {
        "rust" => rust_limit(m),
        _ => 1024,
    }
}

/// The question for the languages `keys`, which says what it costs.
pub fn question(m: &Machine, checkout: &Path, keys: &[&str]) -> String {
    let runs = match keys.contains(&"rust") {
        true => ",\nand that main's build scripts run in it",
        false => "",
    };
    format!(
        "\n{} is a checkout of Theseus itself, whose Rust code the servers above do not serve. It can have servers of its own that\n\
         are always on: up to {}. They read a clone of {REPOSITORY}\n\
         (~/.local/share/theseus-lsp/served/theseus) that is moved to its main every five minutes{runs}. Set those up too? [y/N]",
        m.short(checkout),
        costs(m, keys),
    )
}

/// A third of the memory, and no more than the 8 GB that hold all but the heaviest use (docs/lsp-service.md, "Memory").
fn rust_limit(m: &Machine) -> u64 {
    (m.memory_mib / 3 / 512 * 512).clamp(1024, 8192)
}

/// The files of the services for `keys`, with the servers of `found`; and Theseus's lines for them. A service whose server is not found
/// now keeps the files it has. `hidden`: what its unit hides beside the template's.
pub fn wants(
    m: &Machine,
    p: &Places,
    keys: &[&str],
    found: &[Server],
    hidden: &[PathBuf],
) -> (Vec<Want>, String) {
    let mut lines = String::new();
    if keys.is_empty() {
        return (Vec::new(), lines);
    }
    let file = |path: PathBuf, text: String, mode: u32| Want {
        path,
        bytes: text.into(),
        mode,
    };
    // The clone is moved to this repository's main, whatever its origin says by then.
    let from = format!("from={REPOSITORY}\n");
    let mut out = vec![file(
        script(p),
        MOVE_SCRIPT.replacen("from=origin\n", &from, 1),
        0o755,
    )];
    out.extend(
        UNITS
            .iter()
            .map(|(n, t)| file(p.units.join(n), (*t).into(), 0o644)),
    );
    for s in SERVICES.iter().filter(|s| keys.contains(&s.key)) {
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
        let server = found.iter().find(|f| f.key == s.key);
        let Some((server, at)) = server.and_then(|f| Some((f, f.at.as_ref()?))) else {
            continue;
        };
        out.push(file(settings(p, s), fitted(m, s, server, at), 0o600));
        let mut limit_text = format!(
            "# By `theseus lsp setup`: this service's memory limit; past it, it is ended and started again.\n[Service]\nMemoryMax={}M\n",
            most(m, s)
        );
        for h in hidden {
            limit_text.push_str(&format!(
                "InaccessiblePaths=\"-{}\"\n",
                h.display().to_string().replace('%', "%%")
            ));
        }
        out.push(file(limit(p, s), limit_text, 0o644));
    }
    (out, lines)
}

/// `deploy/lsp`'s settings for `s` with this machine's program, `PATH` and memory.
fn fitted(m: &Machine, s: &Service, server: &Server, at: &Path) -> String {
    let program = path(m, at);
    let mut out = String::new();
    for line in s.settings.lines() {
        if let Some(rest) = line.strip_prefix("command = [\"") {
            let after = rest.split_once('"').map_or("]", |(_, a)| a);
            out.push_str(&format!("command = [{program}{after}\n"));
        } else if line.starts_with("PATH = ") {
            out.push_str(&format!("PATH = {}\n", path_of(m, &server.path)));
        } else if line.starts_with("keep_free_mib = ") {
            out.push_str(&format!("keep_free_mib = {}\n", m.memory_mib / 2));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Whether `at` is a clone made for this and used for nothing else, as far as it can be told: a folder and no link, whose `origin` is the
/// address it is cloned from, and which is on no branch but main.
fn is_the_clone(at: &Path) -> bool {
    let dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let read = |f: &str| std::fs::read_to_string(at.join(".git").join(f)).unwrap_or_default();
    let head = read("HEAD");
    let of = origin(&read("config"));
    dir(at)
        && dir(&at.join(".git"))
        && of.is_some_and(|u| u == REPOSITORY || u == format!("{REPOSITORY}.git"))
        && (head.trim() == "ref: refs/heads/main" || !head.starts_with("ref: "))
}

/// The clone, made where there is none. One that is there is used as it is where it is one of these: what moves it never forces.
/// Whether it was made now.
pub fn clone_it(p: &Places) -> Result<bool> {
    let at = clone_at(p);
    if std::fs::symlink_metadata(&at).is_ok() {
        if !is_the_clone(&at) {
            bail!("{} is there already, and is no plain clone of {REPOSITORY} on its main: move it away first", at.display());
        }
        return Ok(false);
    }
    println!("Cloning {REPOSITORY} (this takes a while)...");
    std::fs::create_dir_all(at.parent().context("the clone's folder")?)?;
    let out = Command::new("git")
        .args([
            "clone",
            "--quiet",
            "--single-branch",
            "--branch",
            "main",
            REPOSITORY,
        ])
        .arg(&at)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .context("git")?;
    if !out.status.success() {
        bail!("git clone: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(true)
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
            "https://github.com/zeroaltitude/theseus.git",
            "git@github.com:zeroaltitude/theseus.git",
            "ssh://git@github.com/zeroaltitude/Theseus",
        ] {
            assert_eq!(address(url), "github.com/zeroaltitude/theseus", "{url}");
        }
        assert_eq!(address(REPOSITORY), "github.com/zeroaltitude/theseus");
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("projects/mine/theseus");
        std::fs::create_dir_all(at.join(".git")).unwrap();
        std::fs::create_dir_all(at.join("crates/theseusd")).unwrap();
        std::fs::write(at.join("crates/theseusd/Cargo.toml"), "").unwrap();
        let folders = [d.path().join("projects")];
        let has = |config: String| {
            std::fs::write(at.join(".git/config"), config).unwrap();
            checkout(&folders)
        };
        assert_eq!(checkout(&folders), None, "no origin");
        let remote = |name: &str, url: &str| {
            format!("[core]\n\tbare = false\n[remote \"{name}\"]\n\tfetch = x\n\turl = {url}\n")
        };
        let of = format!("{REPOSITORY}.git");
        assert_eq!(has(remote("origin", &of)), Some(at.clone()));
        let fork = remote("origin", "https://github.com/someone/theseus.git");
        assert_eq!(has(fork + &remote("upstream", &of)), None, "a fork");
        assert_eq!(
            has(remote(
                "origin",
                "https://elsewhere.test/zeroaltitude/theseus"
            )),
            None
        );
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
            run: None,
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
        let hidden = [h.join("100% mine/state")];
        let (all, lines) = wants(&m, &p, &["rust", "typescript"], &found, &hidden);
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
        let limit = text("theseus-lsp@rust-theseus.service.d/memory.conf");
        assert!(
            limit.contains("MemoryMax=7680M") && limit.contains("100%% mine/state\""),
            "{limit}"
        );
        let moves = text("served-checkout.sh");
        assert!(
            moves.contains(&format!("\nfrom={REPOSITORY}\n")) && !moves.contains("from=origin"),
            "{moves}"
        );
        let t: toml::Table = lines.parse().unwrap();
        let servers = t["lsp"]["servers"].as_table().unwrap();
        let (kept, more) = wants(&m, &p, &["python"], &found, &[]);
        assert!(
            !kept.iter().any(|w| w.path.ends_with("py-theseus.toml"))
                && more.contains("py-theseus.sock"),
            "one whose server is gone for now keeps what it has"
        );
        assert_eq!(
            costs(&m, &["rust", "python"]),
            "7.5 GB for Rust, 1 GB for Python"
        );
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
    fn a_checkout_of_the_persons_own_is_not_taken_for_the_clone() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("clone");
        std::fs::create_dir_all(at.join(".git")).unwrap();
        let put = |url: &str, head: &str| {
            std::fs::write(
                at.join(".git/config"),
                format!("[remote \"origin\"]\n\turl = {url}\n"),
            )
            .unwrap();
            std::fs::write(at.join(".git/HEAD"), head).unwrap();
        };
        put(REPOSITORY, "ref: refs/heads/main\n");
        assert!(is_the_clone(&at));
        put(REPOSITORY, "0123456789abcdef0123456789abcdef01234567\n");
        assert!(is_the_clone(&at), "as the timer leaves it");
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&at, &link).unwrap();
        assert!(!is_the_clone(&link));
        put(REPOSITORY, "ref: refs/heads/mine\n");
        assert!(!is_the_clone(&at));
        put(
            "https://github.com/someone/theseus.git",
            "ref: refs/heads/main\n",
        );
        assert!(!is_the_clone(&at));
    }
}

//! What is on this machine (issue 161): the language servers a person has, where their projects may be, and how much
//! memory there is. Everything is looked for and nothing is run, but for one question: where there is a TypeScript to run, how
//! old the Node is that would ([`old_node`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The folders under the home that hold most people's projects, when none is named.
const USUAL: [&str; 8] = [
    "projects", "src", "code", "work", "dev", "git", "repos", "Projects",
];

/// The oldest Node that runs TypeScript's server, and the oldest TypeScript that is one.
const NODE: u32 = 20;
const TSC: u32 = 7;

/// The longest a program may take to say its version.
const VERSION_WITHIN: Duration = Duration::from_secs(10);

/// This machine, as this user has it.
#[derive(Debug, Clone)]
pub struct Machine {
    pub home: PathBuf,
    pub path: Vec<PathBuf>,
    pub memory_mib: u64,
    /// `RUSTUP_HOME`, or `~/.rustup`.
    pub rustup: PathBuf,
}

/// One language's server, as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// The language's name in the hub's file.
    pub key: &'static str,
    /// The language and the server, as a person reads them.
    pub language: &'static str,
    pub program: &'static str,
    pub at: Option<PathBuf>,
    /// The folders its `PATH` must begin with.
    pub path: Vec<PathBuf>,
    /// How to get it, or the rest of it, as a person reads it.
    pub get: String,
    /// The one command that does, where one is enough as this machine is now.
    pub run: Option<String>,
    /// What was found and is no use, or what is missing beside it.
    pub note: Option<String>,
}

impl Machine {
    /// This one, from this process's environment.
    pub fn here() -> anyhow::Result<Self> {
        let var = |n: &str| {
            std::env::var_os(n)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME")
            .filter(|h| h.is_absolute())
            .ok_or_else(|| anyhow::anyhow!("HOME is not set"))?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let total = crate::config::memory_mib(Path::new("/proc/meminfo"), "MemTotal");
        Ok(Self {
            rustup: var("RUSTUP_HOME").unwrap_or_else(|| home.join(".rustup")),
            path: std::env::split_paths(&path)
                .filter(|p| p.is_absolute())
                .collect(),
            memory_mib: total.unwrap_or(0),
            home,
        })
    }

    /// `p` as a person writes it.
    pub fn short(&self, p: &Path) -> String {
        match p.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => p.display().to_string(),
        }
    }

    /// The three servers the setup knows, found or not.
    pub fn servers(&self) -> Vec<Server> {
        vec![self.rust(), self.python(), self.typescript()]
    }

    /// The usual project folders that are there.
    pub fn usual_folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for d in USUAL.iter().map(|u| self.home.join(u)) {
            // One folder under two names (a disk that does not tell their case apart) is one.
            let same = |o: &PathBuf| o.canonicalize().ok() == d.canonicalize().ok();
            if d.is_dir() && !out.iter().any(same) {
                out.push(d);
            }
        }
        out
    }

    /// The programs `name` in the folders of `PATH` and in `more`.
    fn all(&self, name: &str, more: &[&str]) -> Vec<PathBuf> {
        let more = more.iter().map(|m| self.home.join(m));
        let mut out: Vec<PathBuf> = Vec::new();
        for p in self.path.iter().cloned().chain(more).map(|d| d.join(name)) {
            if runs(&p) && !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// rust-analyzer, a toolchain's own: the default toolchain's, else the first that has one. rustup's proxy is never
    /// taken (it follows a project's own toolchain, and may install one), and the hub takes no other.
    fn rust(&self) -> Server {
        let all = self.rustup.join("toolchains");
        let default = std::fs::read_to_string(self.rustup.join("settings.toml"))
            .ok()
            .and_then(|t| t.parse::<toml::Table>().ok())
            .and_then(|t| Some(t.get("default_toolchain")?.as_str()?.to_string()));
        let mut names: Vec<String> = std::fs::read_dir(&all)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort_by_key(|n| {
            (
                default.as_ref() != Some(n),
                !n.starts_with("stable"),
                n.clone(),
            )
        });
        let bin = |n: &String| all.join(n).join("bin/rust-analyzer");
        let found = names.iter().find(|n| runs(&bin(n)));
        let source = found.is_some_and(|n| all.join(n).join("lib/rustlib/src/rust").is_dir());
        let other = self.all("rust-analyzer", &[]);
        let own = |p: &&PathBuf| !p.starts_with(&self.home);
        const ADD: &str = "rustup component add rust-analyzer rust-src";
        let (get, run, note) = match found {
            Some(_) if source => (String::new(), None, None),
            Some(n) => {
                let add = format!("rustup component add rust-src --toolchain {n}");
                let note = "without the standard library's source it knows less";
                (add.clone(), Some(add), Some(note.into()))
            }
            None if names.is_empty() => (
                format!("install Rust with rustup (https://rustup.rs), then: {ADD}"),
                None,
                (other.iter().find(own)).map(|p| {
                    format!(
                        "{} is no rustup toolchain's, and only one of those is used",
                        p.display()
                    )
                }),
            ),
            None => (ADD.into(), Some(ADD.into()), None),
        };
        Server {
            key: "rust",
            language: "Rust",
            program: "rust-analyzer",
            at: found.map(bin),
            path: vec![self.home.join(".cargo/bin")],
            get,
            run,
            note,
        }
    }

    fn python(&self) -> Server {
        const PLACES: [&str; 2] = [".local/bin", ".cargo/bin"];
        let has = |p: &str| !self.all(p, &PLACES).is_empty();
        let run = match (has("uv"), has("pipx")) {
            (false, true) => Some("pipx install ty"),
            (true, _) => Some("uv tool install ty"),
            _ => None,
        };
        Server {
            key: "python",
            language: "Python",
            program: "ty",
            get: run
                .unwrap_or("uv tool install ty   (uv: https://docs.astral.sh/uv)")
                .into(),
            run: run.map(String::from),
            at: self.all("ty", &PLACES).into_iter().next(),
            path: Vec::new(),
            note: None,
        }
    }

    /// TypeScript's own server, which is `tsc` from version 7 on, and a Node that runs it.
    fn typescript(&self) -> Server {
        const OWN: &str = ".local/share/theseus-lsp/typescript/node_modules/.bin";
        let node = self.node();
        let (mut at, mut note) = (None, None);
        for p in self.all("tsc", &[OWN]) {
            match package_version(&p) {
                Some(v) if v >= TSC => at = at.or(Some(p)),
                Some(v) => {
                    note = Some(format!(
                        "{} is TypeScript {v}, and {TSC} is the first that is a server",
                        self.short(&p)
                    ));
                }
                None => {}
            }
        }
        let npm = "npm install --prefix ~/.local/share/theseus-lsp/typescript typescript@7";
        // Asked only where there is something for it to run.
        let old = match (&at, &node) {
            (Some(_), Some(n)) => old_node(n),
            (Some(p), None) => Some(format!("{} needs a Node to run it", self.short(p))),
            _ => None,
        };
        let (get, run) = match (&node, &old) {
            (Some(_), None) => (npm.to_string(), Some(npm.to_string())),
            (_, Some(_)) => (
                format!("Node {NODE} or later (https://nodejs.org), first on your PATH"),
                None,
            ),
            _ => (
                format!("Node {NODE} or later (https://nodejs.org), then: {npm}"),
                None,
            ),
        };
        if old.is_some() {
            (at, note) = (None, old);
        }
        Server {
            key: "typescript",
            language: "TypeScript",
            program: "tsc",
            get,
            run,
            note: note.filter(|_| at.is_none()),
            at,
            path: node.into_iter().collect(),
        }
    }

    /// The folder of the Node that will run TypeScript's server: the first on `PATH`, but one a version manager keeps, whose
    /// path says how new it is, before one that is too old by its path or says nothing.
    fn node(&self) -> Option<PathBuf> {
        let mut nvm: Vec<PathBuf> = std::fs::read_dir(self.home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("bin/node"))
            .filter(|p| runs(p))
            .collect();
        nvm.sort_by_key(|p| std::cmp::Reverse(named_version(p)));
        let all: Vec<PathBuf> = self.all("node", &[]).into_iter().chain(nvm).collect();
        let new = |p: &&PathBuf| named_version(p).is_some_and(|v| v >= NODE);
        let known = all.iter().find(new);
        let first = all.iter().find(|p| named_version(p).is_none());
        known
            .or(first)
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
    }

    /// The hub's memory for this machine.
    pub fn memory(&self) -> Memory {
        Memory::of(self.memory_mib)
    }
}

/// How the memory is shared out, in MiB: all the hub's servers together, and one of each language at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub budget: u64,
    pub rust: u64,
    pub python: u64,
    pub typescript: u64,
}

impl Memory {
    /// Two fifths of `total` for all of them, in steps of 512. One server's limit is what its language was measured to want
    /// (docs/lsp-service.md, "Memory"), more on a machine that has more, and never past the whole.
    pub fn of(total: u64) -> Self {
        let step = |m: u64| m / 512 * 512;
        let budget = step(total * 2 / 5).max(512);
        let one = |wants: u64, share: u64, most: u64| {
            wants.max(step(budget / share).min(most)).min(budget)
        };
        Self {
            budget,
            rust: one(6144, 2, 16384),
            python: 1024.min(budget),
            typescript: one(3072, 4, 8192),
        }
    }

    pub fn for_language(&self, key: &str) -> u64 {
        match key {
            "rust" => self.rust,
            "python" => self.python,
            _ => self.typescript,
        }
    }
}

/// `m` MiB as a person reads it: `6 GB`, `1.5 GB`.
pub fn gb(m: u64) -> String {
    let tenths = (m * 10 + 512) / 1024;
    match tenths % 10 {
        0 => format!("{} GB", tenths / 10),
        t => format!("{}.{t} GB", tenths / 10),
    }
}

/// Whether `p` is a program this user may run.
pub fn runs(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The first number of a version: 24 of `v24.18.0`, 7 of `7.1.2`.
fn major(v: &str) -> Option<u32> {
    let v = v.strip_prefix('v').unwrap_or(v);
    let to = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    v[..to].parse().ok()
}

/// The version in the path of a program a version manager keeps (`.../v24.18.0/bin/node`).
fn named_version(p: &Path) -> Option<u32> {
    p.iter()
        .filter_map(|c| c.to_str())
        .filter(|c| {
            c.starts_with(|c: char| c == 'v' || c.is_ascii_digit()) && c.matches('.').count() == 2
        })
        .filter_map(major)
        .next_back()
}

/// The version of the npm package the program `p` is of, from that package's own file.
fn package_version(p: &Path) -> Option<u32> {
    let at = p.canonicalize().ok()?;
    let file = at.ancestors().skip(1).take(3).find_map(|d| {
        let f = d.join("package.json");
        f.is_file().then_some(f)
    })?;
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (v["name"] == "typescript").then(|| major(v["version"].as_str()?))?
}

/// Why the Node in `dir` will not run TypeScript's server, asked of itself; none when it will.
pub fn old_node(dir: &Path) -> Option<String> {
    let node = dir.join("node");
    let none = || Some(format!("{} did not say its version", node.display()));
    let child = Command::new(&node)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return none() };
    let by = Instant::now() + VERSION_WITHIN;
    while child.try_wait().is_ok_and(|s| s.is_none()) {
        if Instant::now() > by {
            let _ = child.kill();
            let _ = child.wait();
            return none();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let Ok(out) = child.wait_with_output() else {
        return none();
    };
    match major(String::from_utf8_lossy(&out.stdout).trim()) {
        Some(v) if v >= NODE => None,
        Some(v) => Some(format!(
            "{} is Node {v}, and {NODE} is the oldest that runs it",
            node.display()
        )),
        None => none(),
    }
}

/// The variables a server's settings may name, for the hub's own reading of a file before it is written.
pub fn variables(home: &Path, runtime: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("HOME".to_string(), home.display().to_string()),
        ("XDG_RUNTIME_DIR".to_string(), runtime.display().to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn program(at: &Path, says: &str) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, format!("#!/bin/sh\necho '{says}'\n")).unwrap();
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn machine(home: &Path) -> Machine {
        Machine {
            home: home.to_path_buf(),
            path: vec![home.join("bin")],
            memory_mib: 16_000,
            rustup: home.join(".rustup"),
        }
    }

    #[test]
    fn memory_is_sized_to_the_machine() {
        let of = |gib: u64| {
            let m = Memory::of(gib * 1000);
            (m.budget, m.rust, m.python, m.typescript)
        };
        assert_eq!(of(2), (512, 512, 512, 512));
        assert_eq!(of(8), (3072, 3072, 1024, 3072));
        assert_eq!(of(16), (6144, 6144, 1024, 3072));
        assert_eq!(of(24), (9216, 6144, 1024, 3072));
        assert_eq!(
            of(64),
            (25600, 12800, 1024, 6144),
            "and the three fit together"
        );
        assert_eq!(of(512), (204_800, 16_384, 1024, 8192));
        assert_eq!(
            (gb(6144), gb(15_990), gb(512)),
            ("6 GB".into(), "15.6 GB".into(), "0.5 GB".into())
        );
    }

    #[test]
    fn a_bare_machine_has_no_server_and_is_told_how_to_get_each() {
        let d = tempfile::tempdir().unwrap();
        let all = machine(d.path()).servers();
        assert!(all.iter().all(|s| s.at.is_none()));
        let get: Vec<&str> = all.iter().map(|s| s.get.as_str()).collect();
        assert!(
            get[0].contains("rustup.rs") && get[0].contains("component add rust-analyzer"),
            "{get:?}"
        );
        assert!(
            get[1].contains("install ty") && get[2].contains("nodejs.org"),
            "{get:?}"
        );
        assert!(
            all.iter().all(|s| s.run.is_none()),
            "none is one command away"
        );
        assert!(machine(d.path()).usual_folders().is_empty());
    }

    /// The default toolchain's rust-analyzer before another's, whatever the processor; a program that is not what it is
    /// named for, and a TypeScript that is no server yet, are not taken.
    #[test]
    fn each_server_is_found_where_its_own_tool_puts_it() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        for t in [
            "1.98.1-aarch64-unknown-linux-gnu",
            "stable-aarch64-unknown-linux-gnu",
        ] {
            program(
                &h.join(".rustup/toolchains")
                    .join(t)
                    .join("bin/rust-analyzer"),
                "ra",
            );
        }
        let m = machine(h);
        let stable =
            h.join(".rustup/toolchains/stable-aarch64-unknown-linux-gnu/bin/rust-analyzer");
        assert_eq!(m.rust().at.as_ref(), Some(&stable));
        assert!(m.rust().get.contains("rust-src"), "{:?}", m.rust());
        std::fs::write(
            h.join(".rustup/settings.toml"),
            "version = \"12\"\ndefault_toolchain = \"1.98.1-aarch64-unknown-linux-gnu\"\n",
        )
        .unwrap();
        let src =
            h.join(".rustup/toolchains/1.98.1-aarch64-unknown-linux-gnu/lib/rustlib/src/rust");
        std::fs::create_dir_all(src).unwrap();
        let r = m.rust();
        assert!(r.at.unwrap().display().to_string().contains("1.98.1"));
        assert_eq!((r.get.as_str(), r.note), ("", None));

        program(&h.join(".local/bin/ty"), "ty 0.0.40");
        assert_eq!(m.python().at, Some(h.join(".local/bin/ty")));

        // A TypeScript by its package's own file: 5 is no server, 7 is; and a Node a version manager keeps before one that
        // says nothing of its age.
        let package = |at: &Path, v: &str| {
            program(&at.join("typescript/bin/tsc"), "");
            std::fs::write(
                at.join("typescript/package.json"),
                format!(r#"{{"name":"typescript","version":"{v}"}}"#),
            )
            .unwrap();
            std::fs::create_dir_all(at.join(".bin")).unwrap();
            std::os::unix::fs::symlink("../typescript/bin/tsc", at.join(".bin/tsc")).unwrap();
        };
        assert!(m.typescript().get.starts_with("Node "), "there is none");
        package(&h.join("old"), "5.9.2");
        let m = Machine {
            path: vec![h.join("bin"), h.join("old/.bin")],
            ..m
        };
        program(&h.join("bin/node"), "v12.1.0");
        let t = m.typescript();
        assert_eq!((t.at, t.path), (None, vec![h.join("bin")]));
        assert!(t.note.unwrap().contains("TypeScript 5"));
        assert!(t.run.unwrap().starts_with("npm install"));
        program(&h.join(".nvm/versions/node/v9.0.0/bin/node"), "v9.0.0");
        program(&h.join(".nvm/versions/node/v24.18.0/bin/node"), "v24.18.0");
        let own = h.join(".local/share/theseus-lsp/typescript/node_modules");
        package(&own, "7.1.2");
        let nvm = h.join(".nvm");
        std::fs::rename(&nvm, h.join("away")).unwrap();
        let t = m.typescript();
        assert_eq!((t.at, t.run), (None, None));
        assert!(t.note.unwrap().contains("is Node 12"), "too old to run it");
        std::fs::rename(h.join("away"), &nvm).unwrap();
        let t = m.typescript();
        assert_eq!((t.at, t.note), (Some(own.join(".bin/tsc")), None));
        let node = h.join(".nvm/versions/node/v24.18.0/bin");
        assert_eq!(t.path, std::slice::from_ref(&node));
        assert_eq!(old_node(&node), None);
        assert!(old_node(&h.join("bin")).unwrap().contains("is Node 12"));
        assert!(old_node(&h.join("nowhere"))
            .unwrap()
            .contains("did not say"));
    }
}

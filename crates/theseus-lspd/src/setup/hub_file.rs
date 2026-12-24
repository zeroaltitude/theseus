//! The hub's settings file as the setup writes it (issue 161): the file a person could write by hand, from what was found on
//! this machine. Every key's meaning is in `docs/lsp-service.md`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::machine::{old_node, runs, Machine, Memory, Server};
use crate::config::plain;

/// The broker's place, in the file and in the unit.
pub const BROKER: &str = ".local/lib/theseus-lsp/theseus-lspd";

/// A TOML string.
fn quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// `p` as the file names it: under `~/` where it is in the home, a `$` in it written twice.
pub fn path(m: &Machine, p: &Path) -> String {
    quoted(&plain(&m.short(p)))
}

/// `PATH` as a server's settings have it: `dirs` first, then the system's own.
pub fn path_of(m: &Machine, dirs: &[PathBuf]) -> String {
    let short = |d: &PathBuf| match m.short(d).strip_prefix("~/") {
        Some(rest) => format!("$HOME/{}", plain(rest)),
        None => plain(&m.short(d)),
    };
    let mut all: Vec<String> = dirs.iter().map(short).collect();
    for d in ["/usr/local/bin", "/usr/bin", "/bin"] {
        if !dirs.iter().any(|p| p == Path::new(d)) {
            all.push(d.into());
        }
    }
    quoted(&all.join(":"))
}

/// One language's tables.
pub fn language(m: &Machine, s: &Server, memory: Memory) -> Option<String> {
    let at = path(m, s.at.as_ref()?);
    let max = memory.for_language(s.key);
    let env = path_of(m, &s.path);
    Some(match s.key {
        "rust" => format!(
            "# rust-analyzer runs nothing of a project's own here: no build script, no macro, no check after a save. The hub\n\
             # refuses a file that says otherwise, and a project that names its own toolchain or programs.\n\
             [languages.rust]\n\
             command = [{at}]\n\
             memory_max_mib = {max}\n\
             ready = \"status\"\n\
             start_timeout_secs = 120\n\
             initialize_from = \"rust-analyzer\"\n\n\
             [languages.rust.env]\n\
             PATH = {env}\n\n\
             [languages.rust.settings.rust-analyzer]\n\
             checkOnSave = false\n\
             files.watcher = \"client\"\n\
             cachePriming.enable = false\n\
             cargo.buildScripts.enable = false\n\
             cargo.targetDir = true\n\
             procMacro.enable = false\n"
        ),
        "python" => format!(
            "[languages.python]\n\
             command = [{at}, \"server\"]\n\
             memory_max_mib = {max}\n\
             watch = [\"py\", \"pyi\", \"toml\"]\n"
        ),
        _ => format!(
            "[languages.typescript]\n\
             command = [{at}, \"--lsp\", \"--stdio\"]\n\
             memory_max_mib = {max}\n\
             languages = [\"typescript\", \"typescriptreact\", \"javascript\", \"javascriptreact\"]\n\
             watch = [\"ts\", \"tsx\", \"mts\", \"cts\", \"js\", \"jsx\", \"mjs\", \"cjs\", \"json\"]\n\n\
             [languages.typescript.env]\n\
             PATH = {env}\n"
        ),
    })
}

/// The line that has no server see `all`.
pub fn never(m: &Machine, all: &[PathBuf]) -> String {
    let all: Vec<String> = all.iter().map(|f| path(m, f)).collect();
    format!(
        "never = [{}]   # and not these: Theseus's own\n",
        all.join(", ")
    )
}

/// The whole file, for the servers that were found. `never`: folders and files that no server may see or serve, beside those the hub
/// hides by itself.
pub fn text(m: &Machine, folders: &[PathBuf], never: &[PathBuf], servers: &[Server]) -> String {
    let memory = m.memory();
    let serves: Vec<String> = folders.iter().map(|f| path(m, f)).collect();
    let hidden = match never.is_empty() {
        true => String::new(),
        false => self::never(m, never),
    };
    let mut out = format!(
        "# The language servers Theseus asks about your code, one for each project, started at the first question about it.\n\
         # Written by `theseus lsp setup`: run that again to add a language or a folder. Or change this file (docs/lsp-service.md\n\
         # has every key): the hub goes by a change within half a minute, and the file is then yours, never written again.\n\
         serves = [{}]   # the folders whose projects get one; never keys, Theseus's own state or system folders\n\
         {hidden}\
         memory_budget_mib = {}   # all of them together; past it, the one idle longest is stopped\n\
         idle_secs = 1800   # one that nobody asks for this long is stopped\n\
         lspd = \"~/{BROKER}\"\n",
        serves.join(", "),
        memory.budget,
    );
    for l in servers.iter().filter_map(|s| language(m, s, memory)) {
        out.push('\n');
        out.push_str(&l);
    }
    out
}

/// What an existing file says, as far as the setup goes by it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    pub folders: Vec<PathBuf>,
    /// What no server may see or serve, beside what the hub hides by itself.
    pub never: Vec<PathBuf>,
    /// Its languages, and the program each names.
    pub languages: Vec<(String, PathBuf)>,
}

pub fn said(m: &Machine, text: &str) -> Result<Said> {
    let t: toml::Table = text
        .parse()
        .map_err(|e| crate::config::not_toml(text, &e))
        .context("it is not valid TOML")?;
    let at = |v: &toml::Value| {
        let s = v.as_str()?;
        let of_home = s.strip_prefix("~/").or_else(|| s.strip_prefix("$HOME/"));
        Some(match of_home {
            Some(rest) => m.home.join(rest.replace("$$", "$")),
            None if s == "~" || s == "$HOME" => m.home.clone(),
            None => PathBuf::from(s.replace("$$", "$")),
        })
    };
    let languages = t.get("languages").and_then(|l| l.as_table());
    let all = |key: &str| {
        let a = t.get(key).and_then(|s| s.as_array());
        a.map(|a| a.iter().filter_map(at).collect())
            .unwrap_or_default()
    };
    Ok(Said {
        folders: all("serves"),
        never: all("never"),
        languages: languages
            .into_iter()
            .flatten()
            .filter_map(|(k, l)| Some((k.clone(), at(l.get("command")?.as_array()?.first()?)?)))
            .collect(),
    })
}

/// Give each of `servers` that was not found the program the file `text` has for its language, where that is there and runs.
pub fn keep(m: &Machine, text: &str, servers: &mut [Server]) -> Result<()> {
    let t: toml::Table = text
        .parse()
        .map_err(|e| crate::config::not_toml(text, &e))
        .context("it is not valid TOML")?;
    let has = said(m, text)?;
    for s in servers.iter_mut().filter(|s| s.at.is_none()) {
        let Some((_, program)) = has.languages.iter().find(|(n, p)| n == s.key && runs(p)) else {
            continue;
        };
        if s.key == "typescript" {
            // With the Node it was set up with: the first folder of its PATH.
            let env = t
                .get("languages")
                .and_then(|l| l.get(s.key)?.get("env")?.get("PATH")?.as_str());
            let first = env.and_then(|p| p.split(':').next()).unwrap_or_default();
            let node = match first.strip_prefix("$HOME/") {
                Some(rest) => m.home.join(rest.replace("$$", "$")),
                None => PathBuf::from(first.replace("$$", "$")),
            };
            if old_node(&node).is_some() {
                continue;
            }
            s.path = vec![node];
        }
        s.at = Some(program.clone());
        (s.note, s.run) = (None, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::HubConfig;

    fn machine() -> Machine {
        Machine {
            home: "/home/someone".into(),
            path: Vec::new(),
            memory_mib: 16_000,
            rustup: "/home/someone/.rustup".into(),
        }
    }

    fn servers(m: &Machine) -> Vec<Server> {
        let h = &m.home;
        let one = |key, at: PathBuf, path: Vec<PathBuf>| Server {
            key,
            language: key,
            program: key,
            at: Some(at),
            path,
            get: String::new(),
            run: None,
            note: None,
        };
        vec![
            one(
                "rust",
                h.join(".rustup/toolchains/stable-aarch64-unknown-linux-gnu/bin/rust-analyzer"),
                vec![h.join(".cargo/bin")],
            ),
            one("python", "/usr/bin/ty".into(), vec![]),
            one("typescript", h.join("ts/bin/tsc"), vec!["/usr/bin".into()]),
        ]
    }

    /// What it writes is what the hub reads, on any processor, and the hub's own rules hold for it.
    #[test]
    fn the_hub_reads_what_is_written() {
        let m = machine();
        let text = text(
            &m,
            &[m.home.join("projects"), "/srv/code$2026".into()],
            &["/srv/theseus".into()],
            &servers(&m),
        );
        let vars = super::super::machine::variables(&m.home, Path::new("/run/user/1000"));
        let c = HubConfig::parse(&text, &|n| vars.get(n).cloned())
            .unwrap_or_else(|e| panic!("{e:#}\n{text}"));
        assert_eq!(c.serves, [m.home.join("projects"), "/srv/code$2026".into()]);
        assert!(c.hidden_for("python").contains(&"/srv/theseus".into()));
        assert_eq!(c.socket, Path::new("/run/user/1000/theseus-lsp/hub.sock"));
        assert_eq!(c.lspd, m.home.join(BROKER));
        assert_eq!((c.memory_budget_mib, c.idle.as_secs()), (6144, 1800));
        assert_eq!(c.languages.len(), 3);
        let hidden = c.hidden_for("rust");
        assert!(!hidden.iter().any(|h| c.lspd.starts_with(h)), "{hidden:?}");
        assert!(hidden.iter().any(|h| h.ends_with(".ssh")), "{hidden:?}");
        assert!(
            text.contains("PATH = \"/usr/bin:/usr/local/bin:/bin\""),
            "{text}"
        );
        assert!(
            text.contains("PATH = \"$HOME/.cargo/bin:/usr/local/bin:/usr/bin:/bin\""),
            "{text}"
        );
        // And reads back as what it was made from.
        let s = said(&m, &text).unwrap();
        assert_eq!(s.folders, c.serves);
        assert_eq!(s.never, [PathBuf::from("/srv/theseus")]);
        assert_eq!(s.languages.len(), 3);
        assert_eq!(s.languages[0].1, Path::new("/usr/bin/ty"));
    }
}

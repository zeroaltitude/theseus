//! The service's files in the repository (`deploy/lsp`): each example config is one the broker reads, and the script
//! that keeps a served checkout at main moves only a clean checkout forward.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;
use theseus_lspd::config::{Config, Ready};

fn deploy() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/lsp")
}

#[test]
fn every_example_config_is_read() {
    let home = tempfile::tempdir().unwrap();
    let served = home
        .path()
        .join(".local/share/theseus-lsp/served/theseus/cockpit");
    std::fs::create_dir_all(served).unwrap();
    let var = |name: &str| match name {
        "HOME" => Some(home.path().display().to_string()),
        "XDG_RUNTIME_DIR" => Some("/run/user/1000".to_string()),
        _ => None,
    };
    let mut names = Vec::new();
    for e in std::fs::read_dir(deploy()).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let c = Config::load(&p, &var).unwrap_or_else(|e| panic!("{e:#}"));
        assert!(
            c.command[0].starts_with(&home.path().display().to_string()),
            "{}: no ~ is left for a shell that is not there: {:?}",
            c.name,
            c.command
        );
        assert_eq!(
            c.socket,
            PathBuf::from(format!("/run/user/1000/theseus-lsp/{}.sock", c.name))
        );
        if c.name == "rust-theseus" {
            assert_eq!(c.ready, Ready::Status);
            assert!(c.watch.is_empty(), "it watches for itself");
            let o = &c.initialization_options;
            assert_eq!(o["checkOnSave"], false);
            assert_eq!(o["files"]["watcher"], "server");
            assert_eq!(o["procMacro"]["enable"], true);
            // Warmed at the start it does not fit the example's memory limit (docs/lsp-service.md).
            assert_eq!(o["cachePriming"]["enable"], false);
            assert_eq!(c.section(Some("rust-analyzer")), *o);
            assert!(c.check_token.is_none(), "no check runs, so none is named");
            // rustc's errors by its own analysis, but the two kinds it gets wrong here (issue 162, measured).
            assert_eq!(o["diagnostics"]["experimental"]["enable"], true);
            assert_eq!(o["diagnostics"]["disabled"], json!(["E0277", "E0282"]));
            let rest = c.rest.as_ref().expect("it grows, so it rests (issue 159)");
            assert_eq!(rest.idle_secs, 1800);
            // What a release build of Theseus wants free, and a warm server beside it.
            assert_eq!((rest.keep_free_mib, rest.warm_mib), (12_000, Some(5_500)));
        } else {
            assert!(!c.watch.is_empty(), "{}", c.name);
            assert_eq!(c.initialization_options, json!(null));
        }
        names.push(c.name);
    }
    names.sort();
    assert_eq!(names, ["py-theseus", "rust-theseus", "ts-theseus"]);
}

/// The hub's example (issue 144): read as the hub reads it; its rust-analyzer runs no build script and no macro; it serves
/// the projects folder and never the keys or Theseus's state.
#[test]
fn the_hub_example_is_read_and_runs_no_build_script() {
    let home = tempfile::tempdir().unwrap();
    let h = home.path().canonicalize().unwrap();
    for p in ["projects/game", ".theseus", ".ssh"] {
        std::fs::create_dir_all(h.join(p)).unwrap();
    }
    let var = |name: &str| match name {
        "HOME" => Some(h.display().to_string()),
        "XDG_RUNTIME_DIR" => Some("/run/user/1000".to_string()),
        _ => None,
    };
    let c = theseus_lspd::hub::HubConfig::load(&deploy().join("hub/hub.toml"), &var).unwrap();
    assert_eq!(
        c.socket,
        PathBuf::from("/run/user/1000/theseus-lsp/hub.sock")
    );
    assert_eq!(c.serves, [h.join("projects")]);
    assert_eq!(c.launch, theseus_lspd::hub::Launch::Systemd);
    let langs: Vec<&String> = c.languages.keys().collect();
    assert_eq!(langs, ["python", "rust", "typescript"]);
    let sum: u64 = c.languages.values().map(|l| l.memory_max_mib).sum();
    assert!(
        sum <= c.memory_budget_mib,
        "all three fit the budget at once"
    );
    assert!(c.refuses("rust", &h.join("projects/game")).is_none());
    for p in [".theseus", ".ssh"] {
        assert!(c.refuses("rust", &h.join(p)).is_some(), "{p}");
    }
    let unit = std::fs::read_to_string(deploy().join("theseus-lsp-hub.service")).unwrap();
    assert!(
        unit.contains("--hub --config %h/.config/theseus-lsp/hub.toml"),
        "{unit}"
    );
    // Its walls are enforced: a user manager skips InaccessiblePaths without a user namespace (issue 145).
    assert!(
        unit.lines().any(|l| l.trim() == "PrivateUsers=yes") && unit.contains("InaccessiblePaths="),
        "{unit}"
    );
    // Each broker sees the binary the example names, and never the keys.
    let hidden = c.hidden_for("rust");
    assert!(!hidden.iter().any(|h| c.lspd.starts_with(h)), "{hidden:?}");
    assert!(hidden.iter().any(|h| h.ends_with(".ssh")), "{hidden:?}");
}

/// Git in `dir`, with none of the operator's own configuration.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn the_served_checkout_moves_forward_and_never_over_an_edit() {
    let d = tempfile::tempdir().unwrap();
    let (up, served) = (d.path().join("up"), d.path().join("served"));
    std::fs::create_dir_all(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    let commit = |text: &str| {
        std::fs::write(up.join("a.rs"), text).unwrap();
        git(&up, &["add", "a.rs"]);
        git(&up, &["commit", "-q", "-m", text]);
        git(&up, &["rev-parse", "HEAD"])
    };
    commit("one");
    let from = up.display().to_string();
    git(d.path(), &["clone", "-q", &from, "served"]);
    let run = || {
        Command::new("bash")
            .arg(deploy().join("served-checkout.sh"))
            .arg(&served)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .unwrap()
    };
    let text = || std::fs::read_to_string(served.join("a.rs")).unwrap();
    let two = commit("two");
    let out = run();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(git(&served, &["rev-parse", "HEAD"]), two);
    assert_eq!(text(), "two");
    assert!(run().stdout.is_empty(), "nothing to do says nothing");

    commit("three");
    std::fs::write(served.join("a.rs"), "someone's edit").unwrap();
    let out = run();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("holds edits"));
    assert_eq!(text(), "someone's edit");

    git(&served, &["commit", "-q", "-a", "-m", "someone's commit"]);
    let mine = git(&served, &["rev-parse", "HEAD"]);
    assert!(!run().status.success());
    assert_eq!(git(&served, &["rev-parse", "HEAD"]), mine);
}

//! Where a self branch's code runs (issue 96: on the machine, as the daemon's user, under the self
//! build's mask): the mask it gets and the environment it has, as values. The jobs themselves, on
//! real children, are theseus-kernel's `machine_run` tests and theseusd's `tests/self_build.rs`.
//! Until issue 96 this file was `tests_jail.rs`, the L1 view's.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::launch::{Job, Launcher};
use super::tree::{Place, Tree};
use crate::sandbox::Sandbox;

fn sandbox() -> Sandbox {
    let cfg = crate::sandbox::SandboxConfig::default();
    Sandbox::new(
        &cfg,
        &[PathBuf::from("/work")],
        &[PathBuf::from("/state/store"), PathBuf::from("/sealed")],
    )
}

fn place(state: &Path, repo: &Path) -> Place {
    Place {
        repo: repo.to_path_buf(),
        state: state.to_path_buf(),
        env: vec![(
            OsString::from("GIT_CONFIG_GLOBAL"),
            OsString::from("/dev/null"),
        )],
        launcher: None,
        notify: None,
        stop: None,
        owner: None,
    }
}

/// A real tree, its build tree, a repo with a git directory and a gate copy, under a state dir.
struct Rig {
    _d: tempfile::TempDir,
    state: PathBuf,
    repo: PathBuf,
    tree: Tree,
    gate: PathBuf,
}

fn rig() -> Rig {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().canonicalize().unwrap().join("state");
    let repo = d.path().canonicalize().unwrap().join("repo");
    let tree = Tree {
        slug: "t".into(),
        branch: "self/t".into(),
        dir: state.join("self/trees/t"),
        target: state.join("self/target/t"),
    };
    for p in [
        &tree.dir,
        &tree.target,
        &state.join("self/trees/other"),
        &state.join("self/gates"),
        &state.join("self/reports"),
        &state.join("self/builder/t"),
        &repo.join(".git/hooks"),
    ] {
        std::fs::create_dir_all(p).unwrap();
    }
    let gate = state.join("self/gates/gate-abc.sh");
    std::fs::write(&gate, "gate").unwrap();
    Rig {
        _d: d,
        state,
        repo,
        tree,
        gate,
    }
}

impl Rig {
    fn job(&self) -> Job<'_> {
        Job {
            kind: "test",
            tree: &self.tree,
            ro: vec![self.gate.clone()],
            argv: vec!["true".into()],
            env: vec![(
                "THESEUS_GATE_ROOT".into(),
                self.tree.dir.display().to_string(),
            )],
            log: Path::new("/dev/null"),
            limit: Duration::from_secs(1),
        }
    }
}

fn shown(spec: &theseus_kernel::mask::MaskSpec, dir: &Path) -> Vec<PathBuf> {
    spec.veil
        .iter()
        .find(|v| v.dir == dir)
        .map(|v| v.show.clone())
        .unwrap_or_default()
}

/// The pinned toolchain's `bin` comes before the system's: the host's own
/// `/usr/bin/node` is old enough that the cockpit's tests do not run on it.
#[test]
fn the_pinned_node_comes_first_on_a_self_builds_path() {
    let env = crate::sandbox::self_build_env(Path::new("/home/op"), Path::new("/t/target"));
    let path = env
        .iter()
        .find(|(n, _)| n == "PATH")
        .map(|(_, v)| v.as_str());
    let want = format!(
        "/home/op/.nvm/versions/node/v{}/bin:",
        crate::sandbox::NODE_PIN
    );
    assert!(path.unwrap().starts_with(&want), "{path:?}");
}

/// The command's environment is the one list: cargo told to build only what the lock files name,
/// no compiler wrapper, the build tree, the operator's own `HOME` (no L1 view any more), and
/// nothing of the daemon's own: one `THESEUS_` name, allowed by name, which says what the run was
/// judged on, and no withheld set (nothing is withheld from a run on the machine).
#[test]
fn a_self_builds_environment_is_its_own() {
    let env = crate::sandbox::self_build_env(Path::new("/home/op"), Path::new("/t/target"));
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("CARGO_NET_OFFLINE"), Some("true"));
    assert_eq!(get("CARGO_TARGET_DIR"), Some("/t/target"));
    assert_eq!(get("RUSTC_WRAPPER"), Some(""));
    assert_eq!(get("HOME"), Some("/home/op"));
    assert!(get("PATH").unwrap().contains("/home/op/.cargo/bin:"));
    const TOLD: [&str; 1] = ["THESEUS_VIEW_GRANTS"];
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        names
            .iter()
            .all(|n| (!n.starts_with("THESEUS_") || TOLD.contains(n)) && !n.contains("TOKEN")),
        "{names:?}"
    );
    assert_eq!(
        get("THESEUS_VIEW_GRANTS"),
        Some(crate::sandbox::SELF_BUILD_VIEW)
    );
    assert_eq!(get("THESEUS_VIEW_WITHHELD"), None, "nothing is withheld");
    // The gate echoes it into a log the owner reads: no path of the operator's.
    let v = get("THESEUS_VIEW_GRANTS").unwrap();
    for bad in ["/home/", "/root", ".theseus", "/tmp/", "$"] {
        assert!(!v.contains(bad), "{v:?}");
    }
}

/// `Launcher::prepare` is what the gate runs under: the self build's mask (the floor and the
/// daemon's socket covered, no signing door, the loop's git directory and the gate read-only, of
/// the loop's directory only the tree, the build tree and the gate), and the place's own variables
/// (a test's hermetic git) beside the job's.
#[test]
fn a_launchers_job_gets_its_mask_and_its_variables() {
    let r = rig();
    let launcher = Launcher::new(Arc::new(sandbox()));
    let (mask, env) = launcher.prepare(&place(&r.state, &r.repo), &r.job());
    for kept in ["/state/store", "/sealed"] {
        assert!(
            mask.hide.contains(&PathBuf::from(kept)),
            "{kept}: {:?}",
            mask.hide
        );
    }
    assert!(mask.doors.is_empty());
    assert!(
        mask.read_only.contains(&r.repo.join(".git")),
        "{:?}",
        mask.read_only
    );
    assert!(mask.read_only.contains(&r.gate), "{:?}", mask.read_only);
    let loop_dir = r.state.join("self");
    let mut top = shown(&mask, &loop_dir);
    top.sort();
    assert_eq!(top, ["gates", "target", "trees"].map(PathBuf::from));
    assert_eq!(shown(&mask, &loop_dir.join("trees")), [PathBuf::from("t")]);
    assert_eq!(shown(&mask, &loop_dir.join("target")), [PathBuf::from("t")]);
    assert_eq!(
        shown(&mask, &loop_dir.join("gates")),
        [PathBuf::from("gate-abc.sh")]
    );
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("GIT_CONFIG_GLOBAL"), Some("/dev/null"));
    assert_eq!(get("THESEUS_GATE_ROOT"), r.tree.dir.to_str());
    assert_eq!(get("CARGO_NET_OFFLINE"), Some("true"));
}

/// Review r1's B1 and B2: a self session's own command (the builder's, the fixer's) shows the shared caches, the
/// toolchains, git's user configuration and the loop's git directory read-only, and of the loop's directory only its
/// own places; it gets no signing door.
#[test]
fn a_self_sessions_command_reads_what_later_runs_trust() {
    let r = rig();
    let own = [r.tree.dir.clone(), r.state.join("self/builder/t")];
    let mask = sandbox().self_command_mask(&r.state, &r.repo, &own, &[]);
    let canon = |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
    for trusted in [
        canon("~/.cargo"),
        canon("~/.npm"),
        canon("~/.rustup"),
        canon("~/.gitconfig"),
        r.repo.join(".git"),
    ] {
        assert!(
            mask.read_only.contains(&trusted),
            "{}: {:?}",
            trusted.display(),
            mask.read_only
        );
    }
    assert!(mask.overlay.is_empty() && mask.doors.is_empty(), "{mask:?}");
    let mut top = shown(&mask, &r.state.join("self"));
    top.sort();
    assert_eq!(top, ["builder", "trees"].map(PathBuf::from));
}

/// Review r2's B1 and B2: every directory between the home and a protected path is held in place, so none can be
/// moved away with its cover and another put in its place; the home itself is not (it is not the run's to move).
#[test]
fn the_directories_above_a_protected_path_are_held_in_place() {
    let r = rig();
    let mask = sandbox().self_command_mask(&r.state, &r.repo, &[], &[]);
    let home = theseus_tools::paths::canonical_best_effort(&crate::config::expand("~"));
    let cache =
        theseus_tools::paths::canonical_best_effort(&crate::config::expand("~/.cache/theseus"));
    if cache.starts_with(&home) && cache.parent() != Some(home.as_path()) {
        assert!(
            mask.pin.contains(&cache.parent().unwrap().to_path_buf()),
            "{:?}",
            mask.pin
        );
    }
    assert!(!mask.pin.contains(&home), "{:?}", mask.pin);
}

/// A hidden entry can name a directory that holds the tree (a state dir hidden whole). A cover
/// over it would cover the tree too and the gate would find no script; it is dropped, and every
/// other cover kept, by name.
#[test]
fn a_hidden_directory_that_holds_the_tree_is_not_covered_over_it() {
    let r = rig();
    let sb = Sandbox::new(
        &crate::sandbox::SandboxConfig::default(),
        &[],
        &[
            r.state.join("store"),
            r.state.clone(),
            PathBuf::from("/home/op/.ssh"),
        ],
    );
    let (mask, _) = Launcher::new(Arc::new(sb)).prepare(&place(&r.state, &r.repo), &r.job());
    assert!(!mask.hide.contains(&r.state), "{:?}", mask.hide);
    for kept in [r.state.join("store"), PathBuf::from("/home/op/.ssh")] {
        assert!(mask.hide.contains(&kept), "{}", kept.display());
    }
}

/// Cargo's and npm's words when a branch needs what the lock files do not name become the
/// supply-chain reason; an ordinary compile error does not.
#[test]
fn a_missing_crate_is_a_supply_chain_failure_and_a_type_error_is_not() {
    let missing =
        "error: no matching package named `zq` found\nlocation searched: crates.io index\n\
                   As a reminder, you're using offline mode (--offline) which can sometimes cause \
                   surprising resolution failures";
    let http = "error: failed to get `zq` as a dependency\nCaused by: attempting to make an HTTP \
                request, but --offline was specified";
    let newer = "error: no matching package named `zq` found\nnote: offline mode (via `--offline`) can sometimes cause surprising resolution failures";
    for log in [missing, http, newer] {
        let why = crate::sandbox::supply_chain(log).expect(log);
        assert!(why.contains("lock files name"), "{why}");
    }
    assert!(crate::sandbox::supply_chain("error[E0308]: mismatched types").is_none());
}

/// The packages the pipeline fetched for a gate's lock files are shown to the build (one more
/// entry of the loop's directory) and are two variables (cargo's home, npm's cache); cargo is still
/// told to build only from them. A tree with no such cache gets neither.
#[test]
fn the_packages_fetched_for_a_gate_are_shown_and_named() {
    let r = rig();
    let p = place(&r.state, &r.repo);
    std::fs::write(r.tree.dir.join("Cargo.lock"), "version = 4\n").unwrap();
    let launcher = Launcher::new(Arc::new(sandbox()));
    let get = |env: &[(String, String)], k: &str| {
        env.iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    let (_, env) = launcher.prepare(&p, &r.job());
    assert_eq!(get(&env, "CARGO_HOME"), None);
    assert_eq!(get(&env, "npm_config_cache"), None);

    // The cache is named by the lock files' content.
    let packages = super::deps::Packages::dir_for(&p, &r.tree).unwrap();
    std::fs::create_dir_all(&packages).unwrap();
    std::fs::write(packages.join("ready.json"), r#"{"cargo":true,"npm":false}"#).unwrap();
    let (mask, env) = launcher.prepare(&p, &r.job());
    let loop_dir = r.state.join("self");
    let rest = packages.strip_prefix(&loop_dir).unwrap();
    let first = rest.components().next().unwrap().as_os_str();
    assert!(
        shown(&mask, &loop_dir).contains(&PathBuf::from(first)),
        "{:?}",
        mask.veil
    );
    assert_eq!(
        get(&env, "CARGO_HOME"),
        Some(packages.join("cargo-home").display().to_string())
    );
    assert_eq!(
        get(&env, "npm_config_cache"),
        None,
        "the npm lock did not change"
    );
    assert_eq!(get(&env, "CARGO_NET_OFFLINE").as_deref(), Some("true"));
    // Another lock file than the one the cache was made for is not served by it.
    std::fs::write(r.tree.dir.join("Cargo.lock"), "version = 4\n# moved\n").unwrap();
    assert_eq!(get(&launcher.prepare(&p, &r.job()).1, "CARGO_HOME"), None);
}

/// The builder's build folder (`rsi::builder_dir`) and the gate's build tree are two directories,
/// and the gate is shown neither the folder nor the directory that holds it: what a model compiled
/// there is not in the run a verdict is reached in, whatever a branch's code does. Nor another
/// item's tree, the gates' logs or the reports. The gate builds in its own target.
#[test]
fn the_gate_is_never_shown_what_the_builder_compiled_or_the_loops_records() {
    let r = rig();
    let (mask, env) =
        Launcher::new(Arc::new(sandbox())).prepare(&place(&r.state, &r.repo), &r.job());
    let loop_dir = r.state.join("self");
    let folder = crate::rsi::builder_dir::dir_in(&r.state, "t");
    assert_eq!(folder, loop_dir.join("builder/t"));
    let top = shown(&mask, &loop_dir);
    for never in ["builder", "reports", "review", "base"] {
        assert!(!top.contains(&PathBuf::from(never)), "{never}: {top:?}");
    }
    assert!(!shown(&mask, &loop_dir.join("trees")).contains(&PathBuf::from("other")));
    let target = env.iter().find(|(k, _)| k == "CARGO_TARGET_DIR");
    assert_eq!(target.map(|(_, v)| v.as_str()), r.tree.target.to_str());
}

/// The builder's view is an ordinary job's with the one directory added, and that directory is
/// not masked over when a hidden entry names a directory that holds it. The facilities a self
/// build's gate is given are not the builder's.
#[test]
fn the_builders_view_is_an_ordinary_jobs_with_one_directory_added() {
    let cfg = crate::sandbox::SandboxConfig::default();
    let sb = Sandbox::new(
        &cfg,
        &[PathBuf::from("/work")],
        &[
            PathBuf::from("/state/store"),
            PathBuf::from("/state"),
            PathBuf::from("/sealed"),
        ],
    );
    let folder = PathBuf::from("/state/self/builder/t");
    let view = sb.builder_view(&folder);
    assert_eq!(view.rw, std::slice::from_ref(&folder));
    let mut ordinary = sb.job_view();
    assert!(
        ordinary.rw.is_empty(),
        "an ordinary job's view is as it was"
    );
    assert_eq!(ordinary.facilities, theseus_sandbox::Facilities::NONE);
    assert_eq!(view.facilities, theseus_sandbox::Facilities::NONE);
    // Four allocations are the view's own (the owner, 2026-11-15 17:39:14), pinned to the values
    // decided so that a change is made on purpose; the configured caps are untouched.
    assert_eq!(
        view.limits,
        theseus_sandbox::Limits {
            // The four tmpfs mounts are memory (4 GiB each); the file limit and processes are not.
            scratch_mb: 4 * 1024,
            tmp_mb: 4 * 1024,
            output_mb: 16 * 1024,
            pids: 32 * 1024,
        }
    );
    assert_eq!(
        ordinary.limits,
        theseus_sandbox::Limits::default(),
        "an ordinary job's limits are the configured ones, as they were"
    );
    assert_eq!(ordinary.limits.output_mb, cfg.output_mb);
    assert_eq!(ordinary.limits.scratch_mb, cfg.scratch_mb);
    // A configured value already larger is kept, never lowered.
    let mut big = sb.job_view();
    big.limits.pids = 100_000;
    big.limits.output_mb = 99_999;
    let kept = Sandbox::with_builder_folder(big, &folder);
    assert_eq!((kept.limits.pids, kept.limits.output_mb), (100_000, 99_999));
    assert!(view.egress.is_empty(), "no network");
    // Only a mask over what holds the folder is lifted; the rest of the floor stays hidden.
    ordinary.hidden.retain(|h| h != Path::new("/state"));
    assert_eq!(view.hidden, ordinary.hidden);
    for kept in ["/state/store", "/sealed"] {
        assert!(view.hidden.contains(&PathBuf::from(kept)), "{kept}");
    }
    assert_eq!(view.workspace, sb.job_view().workspace);
    assert_eq!(view.ro_paths, sb.job_view().ro_paths);
    // Cargo's target and `TMPDIR` are both inside the folder, on disk: a large temporary file lands
    // under the folder's bound and not in a memory-backed mount.
    let env = crate::sandbox::builder_env(&folder);
    let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    assert_eq!(
        get("CARGO_TARGET_DIR"),
        Some("/state/self/builder/t/target")
    );
    assert_eq!(get("TMPDIR"), Some("/state/self/builder/t/tmp"));
    for (_, v) in &env {
        assert!(Path::new(v).starts_with(&folder), "{v} is in the folder");
        assert!(view.rw.iter().any(|rw| Path::new(v).starts_with(rw)));
        // And not under any memory-backed mount's path.
        assert!(!["/tmp", "/dev/shm"]
            .iter()
            .any(|m| Path::new(v).starts_with(m)));
    }
}

/// Removal of a tree's folders works though a build made part of them read-only: a plain
/// `remove_dir_all` is refused on such a directory, and the cleanups that call `remove_all` were
/// failing every tick. A directory with no read bit, one with no write bit, a link out of the folder
/// (which is never followed), and a read-only file inside all go, and what the link names stays.
#[test]
fn a_folder_a_build_made_read_only_is_still_removed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(outside.join("keep")).unwrap();
    std::fs::write(outside.join("keep/file"), "mine").unwrap();
    let folder = dir.path().join("folder");
    for d in ["a/b", "locked/inner", "ro/x"] {
        std::fs::create_dir_all(folder.join(d)).unwrap();
    }
    std::fs::write(folder.join("a/b/f"), "x").unwrap();
    std::fs::write(folder.join("ro/x/f"), "x").unwrap();
    std::fs::set_permissions(
        folder.join("ro/x/f"),
        std::fs::Permissions::from_mode(0o400),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("a/link")).unwrap();
    for (d, mode) in [
        ("locked/inner", 0o000),
        ("locked", 0o000),
        ("ro/x", 0o500),
        ("ro", 0o500),
    ] {
        std::fs::set_permissions(folder.join(d), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    super::tree::remove_all(&folder).unwrap();
    assert!(!folder.exists(), "removed");
    assert_eq!(
        std::fs::read_to_string(outside.join("keep/file")).unwrap(),
        "mine",
        "a link out of the folder is not followed"
    );
}

/// `remove_all` never chmods through a link (the round-2 review's blocking finding: a directory
/// swapped for a link between a check and a chmod by path was chmodded at the link's target). The
/// opening step refuses a link, a file and nothing, and a link in the tree to a read-only directory
/// outside it leaves that directory's mode as it was, whatever the mode the removal sets inside.
#[test]
fn removal_never_chmods_through_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(outside.join("inner")).unwrap();
    std::fs::write(dir.path().join("file"), "x").unwrap();
    std::os::unix::fs::symlink(&outside, dir.path().join("link")).unwrap();
    let c = |name: &str| std::ffi::CString::new(dir.path().join(name).to_str().unwrap()).unwrap();
    for refused in ["link", "file", "nothing"] {
        let r = super::tree::open_dir_nofollow(libc::AT_FDCWD, &c(refused));
        assert!(r.is_err(), "{refused} is not opened as a directory");
    }
    assert!(super::tree::open_dir_nofollow(libc::AT_FDCWD, &c("outside")).is_ok());

    let folder = dir.path().join("folder");
    std::fs::create_dir_all(folder.join("sub/locked")).unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("sub/link")).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(
        folder.join("sub/locked"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    std::fs::set_permissions(folder.join("sub"), std::fs::Permissions::from_mode(0o500)).unwrap();
    super::tree::remove_all(&folder).unwrap();
    let mode = std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!folder.exists());
    assert_eq!(mode, 0o555, "the link's target was not touched");
}

//! Where a self branch's code runs (issue 96: on the machine, as the daemon's user; issue 99: bare):
//! the environment it has, as values, and main's sudo tests run through the loop's own launcher. The
//! jobs themselves, on real children, are theseus-kernel's `machine_run` tests and theseusd's
//! `tests/self_build.rs`. Until issue 96 this file was `tests_jail.rs`, the L1 view's.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::launch::{Job, Launcher};
use super::tree::{Place, Tree};
use crate::sandbox::Sandbox;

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
    std::fs::write(state.join("self/gates/gate-abc.sh"), "gate").unwrap();
    Rig {
        _d: d,
        state,
        repo,
        tree,
    }
}

impl Rig {
    fn job(&self) -> Job<'_> {
        Job {
            kind: "test",
            tree: &self.tree,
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

/// `Launcher::prepare` is what the gate runs under, the whole of it: the self build's environment,
/// the job's variables and the place's own (a test's hermetic git) beside them. There is no mask
/// to give (issue 99).
#[test]
fn a_launchers_job_gets_its_variables() {
    let r = rig();
    let (env, packages) = Launcher::new().prepare(&place(&r.state, &r.repo), &r.job());
    assert!(packages.is_none());
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(get("GIT_CONFIG_GLOBAL"), Some("/dev/null"));
    assert_eq!(get("THESEUS_GATE_ROOT"), r.tree.dir.to_str());
    assert_eq!(get("CARGO_NET_OFFLINE"), Some("true"));
    assert_eq!(get("CARGO_TARGET_DIR"), r.tree.target.to_str());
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

/// The packages the pipeline fetched for a gate's lock files are two variables (cargo's home, npm's
/// cache); cargo is still told to build only from them. A tree with no such cache gets neither.
#[test]
fn the_packages_fetched_for_a_gate_are_named() {
    let r = rig();
    let p = place(&r.state, &r.repo);
    std::fs::write(r.tree.dir.join("Cargo.lock"), "version = 4\n").unwrap();
    let launcher = Launcher::new();
    let get = |env: &[(String, String)], k: &str| {
        env.iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    let (env, _) = launcher.prepare(&p, &r.job());
    assert_eq!(get(&env, "CARGO_HOME"), None);
    assert_eq!(get(&env, "npm_config_cache"), None);

    // The cache is named by the lock files' content.
    let packages = super::deps::Packages::dir_for(&p, &r.tree).unwrap();
    std::fs::create_dir_all(&packages).unwrap();
    std::fs::write(packages.join("ready.json"), r#"{"cargo":true,"npm":false}"#).unwrap();
    let (env, held) = launcher.prepare(&p, &r.job());
    assert_eq!(held.map(|k| k.dir), Some(packages.clone()));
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
    assert_eq!(get(&launcher.prepare(&p, &r.job()).0, "CARGO_HOME"), None);
}

/// The builder's build folder (`rsi::builder_dir`) and the gate's build tree are two directories:
/// the gate builds in its own target, never in what a model compiled.
#[test]
fn the_gate_builds_in_its_own_target_not_the_builders_folder() {
    let r = rig();
    let (env, _) = Launcher::new().prepare(&place(&r.state, &r.repo), &r.job());
    let folder = crate::rsi::builder_dir::dir_in(&r.state, "t");
    assert_eq!(folder, r.state.join("self/builder/t"));
    let target = env.iter().find(|(k, _)| k == "CARGO_TARGET_DIR");
    assert_eq!(target.map(|(_, v)| v.as_str()), r.tree.target.to_str());
    assert_ne!(target.map(|(_, v)| PathBuf::from(v)), Some(folder));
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

/// Main's nine sudo tests, which read root's own uid on `/usr/bin/sudo` and the shell: the nine the
/// 2026-12-09 gates recorded as base reds (`rpc/tests_self_backlog/base_reds_clear.rs`), one of them
/// since renamed (`only_the_owners_press_approves_it`).
const SUDO: [&str; 9] = [
    "sudo::tests::a_password_that_cannot_be_kept_out_of_view_is_refused",
    "sudo::tests::only_a_sudo_root_owns_in_directories_root_owns_is_trusted",
    "sudo::tests::the_argv_is_sudos_and_the_password_goes_to_its_input_alone",
    "sudo::tests::the_shell_given_the_password_is_a_file_root_owns",
    "tests_sudo::a_password_the_command_prints_is_scrubbed_from_its_result",
    "tests_sudo::an_approved_call_does_not_run_after_another_participants_message",
    "tests_sudo::every_call_asks_whatever_would_let_another_run_unasked",
    "tests_sudo::only_the_owners_own_press_approves_it",
    "tests_sudo::the_owners_press_runs_one_call_and_the_password_goes_to_sudos_input_alone",
];

/// KEY (issue 99): main's nine sudo tests pass in the loop's own run. They failed in every self gate
/// while the loop's builds ran under L1 and then the light mask (in a user namespace root's files are
/// the overflow uid's) and passed everywhere else. This runs them, from this very test binary, through
/// the daemon's own launcher (`Launcher::run_blocking`, the path every self gate, test run, planted
/// revert and install build takes), and each must pass there. It skips itself inside a self run (the
/// suite runs them there already) and on a machine with no `sudo` (no such test can read one).
#[test]
fn mains_sudo_tests_pass_in_a_self_run() {
    if std::env::var_os(theseus_kernel::machine_run::MARK).is_some() {
        eprintln!("skipped: already inside a self run, where the suite runs these tests");
        return;
    }
    if !Path::new("/usr/bin/sudo").exists() {
        eprintln!("skipped: no /usr/bin/sudo on this machine");
        return;
    }
    let r = rig();
    let exe = std::env::current_exe().unwrap();
    let mut argv: Vec<OsString> = vec![
        exe.into(),
        "--exact".into(),
        "--test-threads".into(),
        "1".into(),
    ];
    argv.extend(SUDO.iter().map(OsString::from));
    let log = r.tree.dir.join("sudo.log");
    let job = Job {
        kind: "tests",
        tree: &r.tree,
        argv,
        env: Vec::new(),
        log: &log,
        limit: Duration::from_secs(600),
    };
    let code = Launcher::new()
        .run_blocking(&place(&r.state, &r.repo), &job)
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let tail = &said[said.len().saturating_sub(6000)..];
    assert_eq!(code, Some(0), "{tail}");
    assert!(said.contains("9 passed; 0 failed"), "{tail}");
}

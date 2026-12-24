//! The builder's build folder (`rsi::builder_dir`) through the core: a self builder's sandboxed
//! command is given one read-write directory, named by its own task, and cargo is pointed at it;
//! no other call is. The launcher here keeps each job's `WrapperArgs`, as a real wrapper would be
//! handed them; the jobs themselves, in real L1, are theseusd's `tests/self_build.rs`.

use std::os::unix::fs::MetadataExt;
use std::sync::Mutex;

use theseus_kernel::job::WrapperArgs;
use theseus_kernel::{Completion, Outcome, Spool};

use super::*;
use crate::rsi::builder_dir;
use crate::rsi::tree;

/// Keeps every job's arguments; settles each job at once unless told to hold it running.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) args: Mutex<Vec<WrapperArgs>>,
    hold: bool,
    /// A file the launch writes to before it returns, as a command that writes at once would.
    writes: Option<PathBuf>,
}

impl crate::toolrun::JobLauncher for Kept {
    fn launch(
        &self,
        spool: &Spool,
        args: &WrapperArgs,
        _: crate::toolrun::JobDone,
    ) -> anyhow::Result<u32> {
        self.args.lock().unwrap().push(args.clone());
        if let Some(f) = &self.writes {
            let mut text = std::fs::read_to_string(f).unwrap_or_default();
            text.push_str("# written as the command started\n");
            std::fs::write(f, text)?;
        }
        if !self.hold {
            let out = spool.result_path(&args.correlation_id);
            std::fs::write(&out, "built\n")?;
            let now = theseus_protocol::now_unix_ms();
            spool.write(&Completion {
                correlation_id: args.correlation_id.clone(),
                outcome: Outcome::Succeeded,
                result_ref: Some(out.to_string_lossy().into_owned()),
                external_op_id: None,
                started_at_ms: now,
                finished_at_ms: now,
                producer: "test".into(),
                signature: None,
                cost_micros: None,
                detail: Some(json!({"exit_code": 0, "sandbox": {"class": "l1"}})),
            })?;
        }
        Ok(std::process::id())
    }
}

pub(super) fn rig(kept: &Arc<Kept>) -> Rig {
    rig_launching(
        fixture(),
        SelfMode::Act,
        None,
        |cfg| {
            cfg.policy.tools.remove("proc.run");
            cfg.tools.proc_sync_secs = 1;
        },
        Some(kept.clone()),
    )
}

/// A self session, its task, and the tree its item opened (a real worktree: a closed item has
/// none, and the folder is only for an open one).
pub(super) fn item(r: &Rig, id: &str) -> (String, tree::Tree) {
    let sid = task_record(r, id);
    let t = tree::open(&r.f.place, id, theseus_protocol::now_unix_ms()).unwrap();
    (sid, t)
}

fn built(cwd: &Path, sandbox: bool) -> Value {
    json!({"argv": ["cargo", "test"], "cwd": cwd, "sandbox": sandbox})
}

fn only(kept: &Kept) -> WrapperArgs {
    let all = kept.args.lock().unwrap();
    assert_eq!(all.len(), 1, "one job was started");
    all[0].clone()
}

fn state(r: &Rig) -> PathBuf {
    r.f.place.state.canonicalize().unwrap()
}

/// KEY: the command is given exactly one directory it can write and keep, which is its item's
/// own, and cargo is told to build there; the rest of its view is an ordinary job's.
#[tokio::test]
async fn a_self_builders_sandboxed_command_keeps_one_directory_and_builds_in_it() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let (sid, t) = item(&r, "sails");
    // The call tries to point cargo elsewhere: its own word does not stand.
    let mut call = built(&t.dir, true);
    call["env"] = json!({"CARGO_TARGET_DIR": "/tmp/mine", "TMPDIR": "/tmp/mine"});
    r.turn(&sid, "proc_run", call).await;
    let args = only(&kept);
    let folder = builder_dir::dir_in(&state(&r), "sails");
    let view = args.sandbox.clone().expect("it ran in L1");
    assert_eq!(
        view.rw,
        std::slice::from_ref(&folder),
        "the one writable, kept place"
    );
    assert!(folder.is_dir(), "made for the command");
    // Cargo builds in the folder's `target`, and temporary files go to its `tmp`: both on disk, in
    // the folder, so large temporaries are not in the view's memory-backed `/tmp`.
    let var = |name: &str| -> Vec<&str> {
        args.env
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    };
    assert_eq!(
        var("CARGO_TARGET_DIR"),
        [folder.join("target").to_str().unwrap()],
        "cargo builds in it"
    );
    assert_eq!(
        var("TMPDIR"),
        [folder.join("tmp").to_str().unwrap()],
        "temporary files go to disk in it"
    );
    assert!(folder.join("target").is_dir() && folder.join("tmp").is_dir());
    // Nothing else of the view moved: an ordinary job's, less the call's own egress list.
    let mut rest = view;
    rest.rw.clear();
    let mut ordinary = r.core.tools.sandbox.job_view();
    ordinary.egress.clone_from(&rest.egress);
    // The view's own allocations (the owner, 2026-11-15 17:39:14); every other limit is the job's.
    assert_eq!(
        (
            rest.limits.scratch_mb,
            rest.limits.tmp_mb,
            rest.limits.output_mb,
            rest.limits.pids
        ),
        (4 * 1024, 4 * 1024, 16 * 1024, 32 * 1024)
    );
    rest.limits = ordinary.limits;
    assert_eq!(rest, ordinary);
    assert!(ordinary.rw.is_empty());
    // And it is not the gate's build tree, nor in the tree, nor a slot.
    assert_ne!(folder, t.target);
    assert!(!folder.starts_with(&t.dir) && !folder.starts_with(&t.target));
    assert!(!folder.starts_with(r.f.place.trees().canonicalize().unwrap()));
}

/// No other principal's call gets it, nor a self session whose tree is not open; the folder is not
/// made for them. A self session's call at L0 does get it (issue 96: its commands run on the
/// machine, and cargo builds in its own folder there as it did in L1; watched since issue 99).
#[tokio::test]
async fn only_a_self_builders_sandboxed_command_with_an_open_tree_gets_the_folder() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let (sid, t) = item(&r, "sails");
    let operator = r.session("operator");
    let work = r._work.path().canonicalize().unwrap();
    r.turn(&operator, "proc_run", built(&work, true)).await;
    let (first, kept_args) = (only(&kept), kept.args.lock().unwrap().len());
    assert_eq!(kept_args, 1);
    assert!(first.sandbox.unwrap().rw.is_empty(), "another principal");
    assert!(first.env.iter().all(|(k, _)| k != "CARGO_TARGET_DIR"));
    assert!(!builder_dir::root_in(&state(&r)).exists(), "none made");

    // A self session's call at L0 builds in its folder too, under the light mask, watched (issue 99).
    r.turn(&sid, "proc_run", built(&t.dir, false)).await;
    let l0 = kept.args.lock().unwrap()[1].clone();
    assert!(l0.sandbox.is_none());
    let folder = builder_dir::dir_in(&state(&r), "sails");
    let target = builder_dir::target_in(&folder).display().to_string();
    assert!(
        l0.env
            .iter()
            .any(|(k, v)| k == "CARGO_TARGET_DIR" && *v == target),
        "{:?}",
        l0.env
    );
    assert!(l0.mask.is_some(), "a self command keeps the light mask");
    assert!(
        l0.env
            .iter()
            .any(|(k, v)| k == theseus_kernel::machine_run::MARK && v.starts_with("command-")),
        "a self command carries its run's mark: {:?}",
        l0.env
    );

    // A self session whose item has no open tree.
    let closed = task_record(&r, "tides");
    r.turn(&closed, "proc_run", built(&work, true)).await;
    let none = kept.args.lock().unwrap()[2].clone();
    assert!(none.sandbox.unwrap().rw.is_empty(), "no open tree");
    assert!(!builder_dir::dir_in(&state(&r), "tides").exists());
}

/// A folder at its bound refuses the next command, and the result tells the builder what to do;
/// emptied, the next command starts.
#[tokio::test]
async fn a_full_folder_refuses_the_next_command_and_says_how_to_empty_it() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let (sid, t) = item(&r, "sails");
    builder_dir::set_max_for_test(1 << 20);
    let folder = builder_dir::ensure(&state(&r), "sails").unwrap();
    std::fs::write(folder.join("debug.bin"), vec![7u8; 2 << 20]).unwrap();
    let said = r.turn(&sid, "proc_run", built(&t.dir, true)).await;
    assert!(kept.args.lock().unwrap().is_empty(), "no job started");
    for want in [
        "reached its limit",
        "cargo clean",
        "CARGO_TARGET_DIR",
        "TMPDIR",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
    std::fs::remove_file(folder.join("debug.bin")).unwrap();
    r.turn(&sid, "proc_run", built(&t.dir, true)).await;
    assert_eq!(kept.args.lock().unwrap().len(), 1, "emptied, it starts");
}

/// A command already running when its folder reaches the bound is stopped by the daemon, with the
/// reason as its result's; a folder under the bound, and a job that is no builder's, are left.
#[tokio::test]
async fn a_running_command_is_stopped_when_its_folder_reaches_the_bound() {
    let kept = Arc::new(Kept {
        hold: true,
        ..Kept::default()
    });
    let r = rig(&kept);
    let (sid, t) = item(&r, "sails");
    builder_dir::set_max_for_test(1 << 20);
    r.turn(&sid, "proc_run", built(&t.dir, true)).await;
    let job = only(&kept).correlation_id;
    let wrapper = crate::peer::Standin::start(&job);
    r.core.spool.write_pid(&job, wrapper.wrapper).unwrap();
    assert_eq!(r.core.stop_jobs_over_builder_bound().await, 0, "under it");

    let folder = builder_dir::dir_in(&state(&r), "sails");
    std::fs::write(folder.join("debug.bin"), vec![7u8; 2 << 20]).unwrap();
    assert_eq!(r.core.stop_jobs_over_builder_bound().await, 1);
    let a = r.core.kernel.action(&job).unwrap().unwrap();
    assert_eq!(a.state, theseus_kernel::ActionState::Cancelled);
    let why = a.resolution.unwrap();
    assert!(
        why.starts_with("stopped by the build folder's limit") && why.contains("cargo clean"),
        "{why}"
    );
    assert_eq!(
        r.core.stop_jobs_over_builder_bound().await,
        0,
        "not stopped twice"
    );
}

/// The folder lives and dies with the item's tree: `close` removes it (either way a tree is
/// closed), and an open starts with none, whatever an earlier item of that name left.
#[tokio::test]
async fn closing_a_tree_removes_its_folder_and_opening_one_starts_with_none() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let state = state(&r);
    for keeping in [false, true] {
        let id = if keeping { "tides" } else { "sails" };
        let t = tree::open(&r.f.place, id, theseus_protocol::now_unix_ms()).unwrap();
        let folder = builder_dir::ensure(&state, id).unwrap();
        std::fs::write(folder.join("lib.rlib"), "what a builder compiled").unwrap();
        // A build left part of it read-only; and the gate's build tree too: both still go.
        let target_too = if keeping {
            vec![]
        } else {
            vec![t.target.join("ro/x")]
        };
        for d in std::iter::once(folder.join("ro/x")).chain(target_too) {
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("f"), "x").unwrap();
            std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o500))
                .unwrap();
            std::fs::set_permissions(
                d.parent().unwrap(),
                std::os::unix::fs::PermissionsExt::from_mode(0o500),
            )
            .unwrap();
        }
        if keeping {
            tree::close_keeping_target(&r.f.place, &t).unwrap();
        } else {
            tree::close(&r.f.place, &t).unwrap();
        }
        assert!(!folder.exists(), "closed (keeping the target: {keeping})");
        assert_eq!(t.target.exists(), keeping, "the gate's build tree");
    }
    // Left behind by an earlier item of the name (a close that could not finish): not inherited.
    let stale = builder_dir::ensure(&state, "gale").unwrap();
    std::fs::write(stale.join("old.rlib"), "an earlier item's").unwrap();
    tree::open(&r.f.place, "gale", theseus_protocol::now_unix_ms()).unwrap();
    assert!(
        !stale.join("old.rlib").exists(),
        "a new item's folder is its own"
    );
}

/// The folder is no slot, and it is on the filesystem the capacity check reads: the check is
/// given a path under `<state>/self`, and the trees it counts are `<state>/self/trees`.
#[tokio::test]
async fn the_folder_is_beside_the_trees_and_on_the_disk_the_capacity_check_reads() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let p = &r.f.place;
    let (_sid, _t) = item(&r, "sails");
    let before = crate::rsi::capacity::trees_open(&p.trees());
    let folder = builder_dir::ensure(&state(&r), "sails").unwrap();
    std::fs::write(folder.join("a.rlib"), vec![1u8; 4096]).unwrap();
    assert_eq!(crate::rsi::capacity::trees_open(&p.trees()), before);
    assert!(!folder.starts_with(p.trees().canonicalize().unwrap()));
    assert_eq!(p.builders().join("sails"), folder);
    // `Core::pipeline_room` reads `place.root()`, or the state dir before it exists.
    let read = std::fs::metadata(p.root()).unwrap().dev();
    assert_eq!(std::fs::metadata(&folder).unwrap().dev(), read);
    assert!(builder_dir::size(&folder) >= 4096, "its bytes are counted");
}

/// Review r1's B2, through the job's own launch: a self session's command that writes the daemon's
/// config as it starts (here, inside the launch itself, before the pid is back) is still the run's
/// reach, and the owner is told: the run's first look is taken before the launch.
#[tokio::test]
async fn a_command_that_writes_the_config_as_it_starts_is_told() {
    let config = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(config.path(), "[self]\n").unwrap();
    let path = config.path().to_path_buf();
    let kept = Arc::new(Kept {
        writes: Some(path.clone()),
        ..Kept::default()
    });
    let r = rig_launching(
        fixture(),
        SelfMode::Act,
        None,
        |cfg| {
            cfg.policy.tools.remove("proc.run");
            cfg.tools.proc_sync_secs = 1;
            cfg.config_file = Some(path.clone());
        },
        Some(kept.clone()),
    );
    let (sid, t) = item(&r, "sails");
    r.turn(&sid, "proc_run", built(&t.dir, false)).await;
    let t0 = std::time::Instant::now();
    let told = loop {
        let told = r
            .core
            .kernel
            .outbox_actions()
            .unwrap()
            .into_iter()
            .filter(|a| crate::outbox::kind_of(a) == "notice")
            .filter(|a| {
                crate::outbox::body_of(a)["text"].as_str().is_some_and(|t| {
                    t.contains("touched something outside its own copy")
                        && t.contains("The daemon's config")
                })
            })
            .count();
        if told > 0 || t0.elapsed() > std::time::Duration::from_secs(20) {
            break told;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(told, 1, "the owner is told once");
}

/// The pre-gate check (build 263) beside the builder's own `proc.run` of the same cargo command
/// in its tree: each phase's place and the job's arguments, side by side.
async fn precheck_and_job(l1_cargo: bool) -> (crate::rsi::precheck::Step, WrapperArgs, PathBuf) {
    let kept = Arc::new(Kept::default());
    let r = rig_launching(
        fixture(),
        SelfMode::Act,
        None,
        |cfg| {
            cfg.policy.tools.remove("proc.run");
            cfg.tools.proc_sync_secs = 1;
            if l1_cargo {
                cfg.sandbox.l1_argv = vec![vec!["cargo".into()]];
            }
        },
        Some(kept.clone()),
    );
    let (sid, t) = item(&r, "sails");
    let (_, argv) = crate::rsi::precheck::argvs().pop().unwrap();
    r.turn(&sid, "proc_run", json!({"argv": argv, "cwd": t.dir}))
        .await;
    let args = only(&kept);
    let mut steps =
        theseus_store::blocking(|| crate::rsi::precheck::steps_for(&r.core.tools, &sid)).unwrap();
    assert_eq!(steps.len(), 2);
    let step = steps.pop().unwrap();
    assert_eq!(
        step.1, argv,
        "the clippy phase, the command the builder ran"
    );
    (step, args, builder_dir::dir_in(&state(&r), "sails"))
}

/// The variables of the build folder and the caches, as an environment holds them.
fn build_vars(env: &[(String, String)]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = env
        .iter()
        .filter(|(k, _)| {
            [
                "CARGO_TARGET_DIR",
                "TMPDIR",
                "CARGO_HOME",
                "npm_config_cache",
            ]
            .contains(&k.as_str())
        })
        .cloned()
        .collect();
    v.sort();
    v
}

/// A builder whose cargo runs on the machine (L0) has its pre-gate check run there exactly as its
/// own `proc.run` of that command does: the same mask, umask and job cgroup, and the build
/// folder's and caches' variables.
#[tokio::test]
async fn an_l0_builders_precheck_runs_as_its_own_command_does() {
    let ((_, _, at, env), args, folder) = precheck_and_job(false).await;
    assert!(
        args.sandbox.is_none(),
        "the builder's cargo ran on the machine"
    );
    let crate::rsi::precheck::Where::Machine(c) = at else {
        panic!("the check runs on the machine too");
    };
    assert!(c.mask.is_some(), "under the light mask");
    assert_eq!(c.mask, args.mask, "the same mask");
    assert_eq!(c.umask, args.umask);
    assert_eq!(c.cgroup, args.cgroup);
    assert_eq!(build_vars(&env), build_vars(&args.env));
    assert!(build_vars(&env)
        .iter()
        .any(|(k, v)| k == "CARGO_TARGET_DIR" && v.starts_with(folder.to_str().unwrap())));
}

/// A builder whose cargo `[sandbox]` puts in L1 (`l1_argv`) has its pre-gate check run in L1, in
/// exactly the view its own `proc.run` of that command gets: its build folder the one
/// read-write directory, the registries its network, the builder's allocations.
#[tokio::test]
async fn an_l1_builders_precheck_runs_in_its_own_commands_view() {
    let ((_, _, at, env), args, folder) = precheck_and_job(true).await;
    let job = args.sandbox.clone().expect("the builder's cargo ran in L1");
    let crate::rsi::precheck::Where::L1(view) = at else {
        panic!("the check runs in L1 too, never on the machine");
    };
    assert_eq!(view, job, "the builder's own view");
    assert_eq!(view.rw, std::slice::from_ref(&folder));
    assert_eq!(build_vars(&env), build_vars(&args.env));
}
